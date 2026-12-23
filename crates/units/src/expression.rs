//! One shared expression evaluator for numeric fields and the assistant calculator.
//!
//! The grammar is deliberately small and bounded: arithmetic (`+ - * / ^`), postfix `%`, unary
//! signs, parentheses, decimal numbers with a dot or comma and an exponent, the functions
//! `sqrt`, `abs`, `min`, `max`, `floor`, `ceil`, `round`, `pow`, `sin`, `cos` and `tan`, the
//! constant `pi`, length/area/angle units with explicit `to` conversions, and a `;`-separated
//! program of expressions and assignments. Every evaluation is finite and bounded in input
//! length, nesting depth, statement count, variable count and exponent magnitude; hostile input
//! becomes a typed error and never a panic.

use std::collections::BTreeMap;
use std::f64::consts::PI;

/// The most UTF-8 bytes one evaluation may carry.
pub const MAX_INPUT_BYTES: usize = 4096;
/// The deepest nesting of parentheses, calls and unary/power chains.
pub const MAX_DEPTH: usize = 64;
/// The most statements in one evaluation.
pub const MAX_STATEMENTS: usize = 64;
/// The most named values an evaluation may hold.
pub const MAX_VARIABLES: usize = 64;
/// The most arguments one function call may carry.
pub const MAX_ARGUMENTS: usize = 64;
/// The largest magnitude allowed for an exponent in `^` or `pow`.
pub const MAX_EXPONENT: f64 = 1024.0;

/// The physical dimension of a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dimension {
    /// A plain number.
    Scalar,
    /// A length, canonical unit millimetres.
    Length,
    /// An area, canonical unit square millimetres.
    Area,
    /// An angle, canonical unit degrees.
    Angle,
}

/// A unit a value may be displayed and converted in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// No unit.
    Scalar,
    /// Millimetres.
    Mm,
    /// Centimetres.
    Cm,
    /// Metres.
    M,
    /// Square millimetres.
    Mm2,
    /// Square centimetres.
    Cm2,
    /// Square metres.
    M2,
    /// Degrees.
    Deg,
    /// Radians.
    Rad,
}

impl Unit {
    /// The wire word of the unit, stable for tool results.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Scalar => "scalar",
            Self::Mm => "mm",
            Self::Cm => "cm",
            Self::M => "m",
            Self::Mm2 => "mm2",
            Self::Cm2 => "cm2",
            Self::M2 => "m2",
            Self::Deg => "deg",
            Self::Rad => "rad",
        }
    }

    /// The suffix a formatted value prints.
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Scalar => "",
            Self::Mm => "mm",
            Self::Cm => "cm",
            Self::M => "m",
            Self::Mm2 => "mm²",
            Self::Cm2 => "cm²",
            Self::M2 => "m²",
            Self::Deg => "deg",
            Self::Rad => "rad",
        }
    }

    /// The dimension this unit measures.
    pub const fn dimension(self) -> Dimension {
        match self {
            Self::Scalar => Dimension::Scalar,
            Self::Mm | Self::Cm | Self::M => Dimension::Length,
            Self::Mm2 | Self::Cm2 | Self::M2 => Dimension::Area,
            Self::Deg | Self::Rad => Dimension::Angle,
        }
    }

    /// Reads one unit word or symbol, including the Russian aliases a maker types.
    pub fn parse(text: &str) -> Option<Self> {
        let word = text.trim().to_lowercase();
        match word.as_str() {
            "mm" | "мм" => Some(Self::Mm),
            "cm" | "см" => Some(Self::Cm),
            "m" | "м" => Some(Self::M),
            "mm2" | "mm²" | "мм2" | "мм²" => Some(Self::Mm2),
            "cm2" | "cm²" | "см2" | "см²" => Some(Self::Cm2),
            "m2" | "m²" | "м2" | "м²" => Some(Self::M2),
            "deg" | "degree" | "degrees" | "°" | "град" => Some(Self::Deg),
            "rad" | "radian" | "radians" | "рад" => Some(Self::Rad),
            _ => None,
        }
    }
}

/// A finite value with its displayed unit; the canonical magnitude is stored per dimension.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Value {
    magnitude: f64,
    unit: Unit,
}

impl Value {
    /// A plain finite number.
    pub fn scalar(number: f64) -> Result<Self, ExpressionError> {
        Self::new(number, Unit::Scalar)
    }

    fn new(magnitude: f64, unit: Unit) -> Result<Self, ExpressionError> {
        checked(magnitude, unit)
    }

    fn from_number(number: f64, unit: Unit) -> Result<Self, ExpressionError> {
        let canonical = match unit {
            Unit::Scalar => number,
            Unit::Mm => number,
            Unit::Cm => number * 10.0,
            Unit::M => number * 1_000.0,
            Unit::Mm2 => number,
            Unit::Cm2 => number * 100.0,
            Unit::M2 => number * 1_000_000.0,
            Unit::Deg => number,
            Unit::Rad => number.to_degrees(),
        };
        Self::new(canonical, unit)
    }

    /// The unit this value is displayed in.
    pub const fn unit(self) -> Unit {
        self.unit
    }

    /// The dimension of this value.
    pub const fn dimension(self) -> Dimension {
        self.unit.dimension()
    }

    /// Whether this value is a plain number.
    pub const fn is_scalar(self) -> bool {
        matches!(self.unit, Unit::Scalar)
    }

    /// The number in the value's own displayed unit.
    pub fn number(self) -> f64 {
        match self.unit {
            Unit::Scalar | Unit::Mm | Unit::Mm2 | Unit::Deg => self.magnitude,
            Unit::Cm => self.magnitude / 10.0,
            Unit::M => self.magnitude / 1_000.0,
            Unit::Cm2 => self.magnitude / 100.0,
            Unit::M2 => self.magnitude / 1_000_000.0,
            Unit::Rad => self.magnitude.to_radians(),
        }
    }

    /// The number in `unit`, or a unit-mismatch error when the dimensions differ.
    pub fn in_unit(self, unit: Unit) -> Result<f64, ExpressionError> {
        if self.unit.dimension() != unit.dimension() {
            return Err(ExpressionError::UnitMismatch);
        }
        Ok(self.number_in(unit))
    }

    fn number_in(self, unit: Unit) -> f64 {
        match unit {
            Unit::Scalar => self.magnitude,
            Unit::Mm => self.magnitude,
            Unit::Cm => self.magnitude / 10.0,
            Unit::M => self.magnitude / 1_000.0,
            Unit::Mm2 => self.magnitude,
            Unit::Cm2 => self.magnitude / 100.0,
            Unit::M2 => self.magnitude / 1_000_000.0,
            Unit::Deg => self.magnitude,
            Unit::Rad => self.magnitude.to_radians(),
        }
    }

    fn convert_to(self, unit: Unit) -> Result<Self, ExpressionError> {
        if self.unit.dimension() != unit.dimension() {
            return Err(ExpressionError::UnitMismatch);
        }
        Self::new(self.magnitude, unit)
    }

    /// The value as a human-readable string with its unit suffix.
    pub fn format(self) -> String {
        let suffix = self.unit.suffix();
        if suffix.is_empty() {
            format_number(self.number())
        } else {
            format!("{} {suffix}", format_number(self.number()))
        }
    }
}

/// A typed refusal from the expression evaluator.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExpressionError {
    /// The text is not a valid expression.
    #[error("invalid expression")]
    Invalid,
    /// A divisor was zero.
    #[error("cannot divide by zero")]
    DivideByZero,
    /// A result or literal overflowed the finite range.
    #[error("the result is too large")]
    Overflow,
    /// A result was NaN.
    #[error("the result is not a finite number")]
    NonFinite,
    /// A function name is not in the grammar.
    #[error("unknown function: {0}")]
    UnknownFunction(String),
    /// A name was neither a constant, a unit nor an assigned variable.
    #[error("unknown variable: {0}")]
    UnknownVariable(String),
    /// A unit word was not recognised.
    #[error("unknown unit: {0}")]
    UnknownUnit(String),
    /// Two compatible-looking operands had different dimensions.
    #[error("the units do not match")]
    UnitMismatch,
    /// A function was called with the wrong number of arguments.
    #[error("wrong number of arguments")]
    Arguments,
    /// The input exceeded [`MAX_INPUT_BYTES`].
    #[error("the expression is too long")]
    TooLong,
    /// The nesting exceeded [`MAX_DEPTH`].
    #[error("the expression is too deeply nested")]
    TooDeep,
    /// The program exceeded [`MAX_STATEMENTS`], [`MAX_VARIABLES`] or [`MAX_ARGUMENTS`].
    #[error("too many expressions or variables")]
    TooMany,
    /// A function's mathematical domain was left.
    #[error("the calculation is outside the function's domain")]
    Domain,
    /// `sin`, `cos` or `tan` received a value without an angle unit.
    #[error("sin, cos and tan need an angle in deg or rad")]
    AngleUnitRequired,
}

impl ExpressionError {
    /// A stable machine code for tool answers.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::DivideByZero => "divide_by_zero",
            Self::Overflow => "overflow",
            Self::NonFinite => "non_finite",
            Self::UnknownFunction(_) => "unknown_function",
            Self::UnknownVariable(_) => "unknown_variable",
            Self::UnknownUnit(_) => "unknown_unit",
            Self::UnitMismatch => "unit_mismatch",
            Self::Arguments => "arguments",
            Self::TooLong => "too_long",
            Self::TooDeep => "too_deep",
            Self::TooMany => "too_many",
            Self::Domain => "domain",
            Self::AngleUnitRequired => "angle_unit",
        }
    }
}

/// One evaluated program: every result, every remaining variable and readable steps.
#[derive(Clone, Debug, PartialEq)]
pub struct Evaluation {
    /// The value of every statement, assignments included, in order.
    pub results: Vec<Value>,
    /// Every named value after the program ran, including inputs.
    pub variables: BTreeMap<String, Value>,
    /// One readable line per statement.
    pub steps: Vec<String>,
}

impl Evaluation {
    /// The last result of the program.
    pub fn result(&self) -> Option<Value> {
        self.results.last().copied()
    }
}

/// Evaluates `source`, a `;`-separated list of expressions and `name = expression` assignments.
pub fn evaluate(source: &str) -> Result<Evaluation, ExpressionError> {
    evaluate_with(source, &[])
}

/// Evaluates `source` with named inputs already bound.
pub fn evaluate_with(source: &str, inputs: &[(String, Value)]) -> Result<Evaluation, ExpressionError> {
    if source.len() > MAX_INPUT_BYTES {
        return Err(ExpressionError::TooLong);
    }
    if inputs.len() > MAX_VARIABLES {
        return Err(ExpressionError::TooMany);
    }
    let mut variables = BTreeMap::new();
    for (name, value) in inputs {
        if !is_identifier(name) || variables.len() >= MAX_VARIABLES {
            return Err(ExpressionError::TooMany);
        }
        variables.insert(name.clone(), *value);
    }
    let mut parser =
        Parser { source, pos: 0, depth: 0, call_args: false, variables, results: Vec::new(), steps: Vec::new() };
    parser.parse_program()?;
    Ok(Evaluation { results: parser.results, variables: parser.variables, steps: parser.steps })
}

/// Evaluates one expression and returns its last value.
pub fn evaluate_value(source: &str) -> Result<Value, ExpressionError> {
    evaluate(source)?.result().ok_or(ExpressionError::Invalid)
}

fn checked(magnitude: f64, unit: Unit) -> Result<Value, ExpressionError> {
    if magnitude.is_nan() {
        return Err(ExpressionError::NonFinite);
    }
    if !magnitude.is_finite() {
        return Err(ExpressionError::Overflow);
    }
    Ok(Value { magnitude, unit })
}

fn finite(value: f64) -> Result<f64, ExpressionError> {
    if value.is_nan() {
        Err(ExpressionError::NonFinite)
    } else if !value.is_finite() {
        Err(ExpressionError::Overflow)
    } else {
        Ok(value)
    }
}

fn add_sub(left: Value, right: Value, subtract: bool) -> Result<Value, ExpressionError> {
    if left.dimension() != right.dimension() {
        return Err(ExpressionError::UnitMismatch);
    }
    let magnitude = if subtract { left.magnitude - right.magnitude } else { left.magnitude + right.magnitude };
    Value::new(finite(magnitude)?, left.unit)
}

fn multiply(left: Value, right: Value) -> Result<Value, ExpressionError> {
    match (left.dimension(), right.dimension()) {
        (Dimension::Scalar, Dimension::Scalar) => Value::new(finite(left.magnitude * right.magnitude)?, Unit::Scalar),
        (Dimension::Scalar, _) => Value::new(finite(left.magnitude * right.magnitude)?, right.unit),
        (_, Dimension::Scalar) => Value::new(finite(left.magnitude * right.magnitude)?, left.unit),
        (Dimension::Length, Dimension::Length) => {
            let unit = square_unit(left.unit).or_else(|| square_unit(right.unit)).unwrap_or(Unit::Mm2);
            Value::new(finite(left.magnitude * right.magnitude)?, unit)
        }
        _ => Err(ExpressionError::UnitMismatch),
    }
}

fn divide(numerator: Value, denominator: Value) -> Result<Value, ExpressionError> {
    if denominator.magnitude == 0.0 {
        return Err(ExpressionError::DivideByZero);
    }
    match (numerator.dimension(), denominator.dimension()) {
        (Dimension::Scalar, Dimension::Scalar) => {
            Value::new(finite(numerator.magnitude / denominator.magnitude)?, Unit::Scalar)
        }
        (_, Dimension::Scalar) => Value::new(finite(numerator.magnitude / denominator.magnitude)?, numerator.unit),
        (Dimension::Length, Dimension::Length) => {
            Value::new(finite(numerator.magnitude / denominator.magnitude)?, Unit::Scalar)
        }
        (Dimension::Area, Dimension::Length) => {
            let unit = root_unit(numerator.unit).unwrap_or(Unit::Mm);
            Value::new(finite(numerator.magnitude / denominator.magnitude)?, unit)
        }
        (Dimension::Area, Dimension::Area) => {
            Value::new(finite(numerator.magnitude / denominator.magnitude)?, Unit::Scalar)
        }
        _ => Err(ExpressionError::UnitMismatch),
    }
}

fn power(base: Value, exponent: Value) -> Result<Value, ExpressionError> {
    if !base.is_scalar() || !exponent.is_scalar() {
        return Err(ExpressionError::UnitMismatch);
    }
    let exponent_value = exponent.number();
    if exponent_value.abs() > MAX_EXPONENT {
        return Err(ExpressionError::Overflow);
    }
    if base.number() == 0.0 && exponent_value < 0.0 {
        return Err(ExpressionError::DivideByZero);
    }
    let result = base.number().powf(exponent_value);
    if result.is_nan() {
        return Err(ExpressionError::Domain);
    }
    Value::new(finite(result)?, Unit::Scalar)
}

fn negate(value: Value) -> Result<Value, ExpressionError> {
    Value::new(finite(-value.magnitude)?, value.unit)
}

fn percent(value: Value) -> Result<Value, ExpressionError> {
    if !value.is_scalar() {
        return Err(ExpressionError::UnitMismatch);
    }
    Value::new(finite(value.magnitude * 0.01)?, Unit::Scalar)
}

fn apply_unit(value: Value, unit: Unit) -> Result<Value, ExpressionError> {
    if !value.is_scalar() {
        return Err(ExpressionError::UnitMismatch);
    }
    Value::from_number(value.number(), unit)
}

fn square_unit(unit: Unit) -> Option<Unit> {
    match unit {
        Unit::Mm => Some(Unit::Mm2),
        Unit::Cm => Some(Unit::Cm2),
        Unit::M => Some(Unit::M2),
        _ => None,
    }
}

fn root_unit(unit: Unit) -> Option<Unit> {
    match unit {
        Unit::Mm2 => Some(Unit::Mm),
        Unit::Cm2 => Some(Unit::Cm),
        Unit::M2 => Some(Unit::M),
        _ => None,
    }
}

fn is_function(name: &str) -> bool {
    matches!(name, "sqrt" | "abs" | "min" | "max" | "floor" | "ceil" | "round" | "pow" | "sin" | "cos" | "tan")
}

fn call_function(name: &str, name_in_source: &str, args: Vec<Value>) -> Result<Value, ExpressionError> {
    match name {
        "sqrt" => {
            expect_arity(&args, 1)?;
            let value = first(&args)?;
            match value.dimension() {
                Dimension::Scalar => {
                    let number = value.number();
                    if number < 0.0 {
                        return Err(ExpressionError::Domain);
                    }
                    Value::new(finite(number.sqrt())?, Unit::Scalar)
                }
                Dimension::Area => {
                    if value.magnitude < 0.0 {
                        return Err(ExpressionError::Domain);
                    }
                    let unit = root_unit(value.unit).unwrap_or(Unit::Mm);
                    Value::new(finite(value.magnitude.sqrt())?, unit)
                }
                _ => Err(ExpressionError::UnitMismatch),
            }
        }
        "abs" => {
            expect_arity(&args, 1)?;
            let value = first(&args)?;
            Value::new(finite(value.magnitude.abs())?, value.unit)
        }
        "min" | "max" => {
            if args.is_empty() {
                return Err(ExpressionError::Arguments);
            }
            let base = first(&args)?;
            let mut chosen = base;
            for value in args.iter().skip(1) {
                if value.dimension() != base.dimension() {
                    return Err(ExpressionError::UnitMismatch);
                }
                let take =
                    if name == "min" { value.magnitude < chosen.magnitude } else { value.magnitude > chosen.magnitude };
                if take {
                    chosen = *value;
                }
            }
            Value::new(chosen.magnitude, base.unit)
        }
        "floor" | "ceil" | "round" => {
            expect_arity(&args, 1)?;
            let value = first(&args)?;
            let number = value.number();
            let rounded = match name {
                "floor" => number.floor(),
                "ceil" => number.ceil(),
                _ => number.round(),
            };
            Value::from_number(finite(rounded)?, value.unit)
        }
        "pow" => {
            expect_arity(&args, 2)?;
            let base = *args.first().ok_or(ExpressionError::Arguments)?;
            let exponent = *args.get(1).ok_or(ExpressionError::Arguments)?;
            power(base, exponent)
        }
        "sin" | "cos" | "tan" => {
            expect_arity(&args, 1)?;
            let value = first(&args)?;
            if value.dimension() != Dimension::Angle {
                return Err(ExpressionError::AngleUnitRequired);
            }
            let radians = value.magnitude.to_radians();
            let result = match name {
                "sin" => radians.sin(),
                "cos" => radians.cos(),
                _ => radians.tan(),
            };
            Value::new(finite(result)?, Unit::Scalar)
        }
        _ => Err(ExpressionError::UnknownFunction(str::to_owned(name_in_source))),
    }
}

fn expect_arity(args: &[Value], expected: usize) -> Result<(), ExpressionError> {
    if args.len() == expected { Ok(()) } else { Err(ExpressionError::Arguments) }
}

fn first(args: &[Value]) -> Result<Value, ExpressionError> {
    args.first().copied().ok_or(ExpressionError::Arguments)
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn format_number(number: f64) -> String {
    if number == 0.0 {
        return "0".to_owned();
    }
    if !number.is_finite() {
        return number.to_string();
    }
    let absolute = number.abs();
    if absolute >= 1.0e12 || absolute < 1.0e-9 {
        let text = format!("{number:e}");
        return text;
    }
    let text = format!("{number:.12}");
    let trimmed = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { text.as_str() };
    if trimmed == "-0" { "0".to_owned() } else { trimmed.to_owned() }
}

struct Parser<'a> {
    source: &'a str,
    pos: usize,
    depth: usize,
    call_args: bool,
    variables: BTreeMap<String, Value>,
    results: Vec<Value>,
    steps: Vec<String>,
}

impl<'a> Parser<'a> {
    fn parse_program(&mut self) -> Result<(), ExpressionError> {
        let mut statements = 0usize;
        loop {
            self.skip_space();
            if self.at_end() {
                break;
            }
            if self.peek_char() == Some(';') {
                self.pos += 1;
                continue;
            }
            statements = statements.saturating_add(1);
            if statements > MAX_STATEMENTS {
                return Err(ExpressionError::TooMany);
            }
            let start = self.pos;
            let before_name = self.pos;
            let name = self.take_ident();
            let assignment = if let Some(name) = name {
                self.skip_space();
                if self.peek_char() == Some('=') {
                    self.pos += 1;
                    Some(name)
                } else {
                    self.pos = before_name;
                    None
                }
            } else {
                self.pos = before_name;
                None
            };
            if let Some(name) = assignment {
                if name.eq_ignore_ascii_case("pi") || is_function(&name.to_ascii_lowercase()) {
                    return Err(ExpressionError::Invalid);
                }
                let value = self.expr()?;
                self.skip_space();
                if !self.at_statement_end() {
                    return Err(ExpressionError::Invalid);
                }
                if !self.variables.contains_key(&name) && self.variables.len() >= MAX_VARIABLES {
                    return Err(ExpressionError::TooMany);
                }
                self.variables.insert(name.clone(), value);
                self.results.push(value);
                self.steps.push(format!("{name} = {}", value.format()));
            } else {
                let value = self.expr()?;
                self.skip_space();
                if !self.at_statement_end() {
                    return Err(ExpressionError::Invalid);
                }
                let text = self.source.get(start..self.pos).unwrap_or("").trim();
                self.results.push(value);
                self.steps.push(format!("{text} = {}", value.format()));
            }
            if self.peek_char() == Some(';') {
                self.pos += 1;
            }
        }
        if self.results.is_empty() {
            return Err(ExpressionError::Invalid);
        }
        Ok(())
    }

    fn expr(&mut self) -> Result<Value, ExpressionError> {
        let mut value = self.add()?;
        loop {
            self.skip_space();
            if self.consume_keyword("to") {
                self.skip_space();
                let unit = self.parse_unit_token()?;
                value = value.convert_to(unit)?;
            } else {
                return Ok(value);
            }
        }
    }

    fn add(&mut self) -> Result<Value, ExpressionError> {
        self.enter()?;
        let result = self.add_inner();
        self.leave();
        result
    }

    fn add_inner(&mut self) -> Result<Value, ExpressionError> {
        let mut left = self.multiply()?;
        loop {
            self.skip_space();
            match self.peek_char() {
                Some('+') => {
                    self.pos += 1;
                    let right = self.multiply()?;
                    left = add_sub(left, right, false)?;
                }
                Some('-') => {
                    self.pos += 1;
                    let right = self.multiply()?;
                    left = add_sub(left, right, true)?;
                }
                _ => return Ok(left),
            }
        }
    }

    fn multiply(&mut self) -> Result<Value, ExpressionError> {
        let mut left = self.unary()?;
        loop {
            self.skip_space();
            match self.peek_char() {
                Some('*') => {
                    self.pos += 1;
                    let right = self.unary()?;
                    left = multiply(left, right)?;
                }
                Some('/') => {
                    self.pos += 1;
                    let right = self.unary()?;
                    left = divide(left, right)?;
                }
                _ => return Ok(left),
            }
        }
    }

    fn unary(&mut self) -> Result<Value, ExpressionError> {
        self.skip_space();
        match self.peek_char() {
            Some('+') => {
                self.pos += 1;
                self.enter()?;
                let result = self.unary();
                self.leave();
                result
            }
            Some('-') => {
                self.pos += 1;
                self.enter()?;
                let result = self.unary();
                self.leave();
                negate(result?)
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Result<Value, ExpressionError> {
        let base = self.postfix()?;
        let before = self.pos;
        self.skip_space();
        if self.peek_char() == Some('^') {
            self.pos += 1;
            self.enter()?;
            let exponent = self.unary();
            self.leave();
            power(base, exponent?)
        } else {
            self.pos = before;
            Ok(base)
        }
    }

    fn postfix(&mut self) -> Result<Value, ExpressionError> {
        let mut value = self.primary()?;
        loop {
            let before = self.pos;
            self.skip_space();
            if self.peek_char() == Some('%') {
                self.pos += 1;
                value = percent(value)?;
                continue;
            }
            if self.at_unit_start() && !self.peek_keyword("to") {
                let unit = self.parse_unit_token()?;
                value = apply_unit(value, unit)?;
                continue;
            }
            self.pos = before;
            return Ok(value);
        }
    }

    fn primary(&mut self) -> Result<Value, ExpressionError> {
        self.skip_space();
        match self.peek_char() {
            Some('(') => {
                self.pos += 1;
                let previous = self.call_args;
                self.call_args = false;
                let value = self.expr();
                self.call_args = previous;
                let value = value?;
                self.skip_space();
                if self.peek_char() != Some(')') {
                    return Err(ExpressionError::Invalid);
                }
                self.pos += 1;
                Ok(value)
            }
            Some(character) if character.is_ascii_digit() || character == '.' => self.number(),
            Some(character) if character.is_ascii_alphabetic() || character == '_' => self.identifier(),
            _ => Err(ExpressionError::Invalid),
        }
    }

    fn number(&mut self) -> Result<Value, ExpressionError> {
        let start = self.pos;
        let mut digits = false;
        while self.peek_char().is_some_and(|character| character.is_ascii_digit()) {
            self.pos += self.char_len();
            digits = true;
        }
        if self.peek_char() == Some('.') {
            self.pos += 1;
            while self.peek_char().is_some_and(|character| character.is_ascii_digit()) {
                self.pos += self.char_len();
                digits = true;
            }
        } else if self.peek_char() == Some(',') && !self.call_args {
            let next = self.peek_after_char();
            if next.is_some_and(|character| character.is_ascii_digit()) {
                self.pos += 1;
                while self.peek_char().is_some_and(|character| character.is_ascii_digit()) {
                    self.pos += self.char_len();
                    digits = true;
                }
            }
        }
        if !digits {
            return Err(ExpressionError::Invalid);
        }
        if matches!(self.peek_char(), Some('e' | 'E')) {
            let mark = self.pos;
            self.pos += 1;
            if matches!(self.peek_char(), Some('+' | '-')) {
                self.pos += 1;
            }
            let exponent = self.pos;
            while self.peek_char().is_some_and(|character| character.is_ascii_digit()) {
                self.pos += self.char_len();
            }
            if self.pos == exponent {
                self.pos = mark;
            }
        }
        let token = self.source.get(start..self.pos).ok_or(ExpressionError::Invalid)?;
        let normal = if token.contains(',') { token.replace(',', ".") } else { token.to_owned() };
        let value: f64 = normal.parse().map_err(|_| ExpressionError::Overflow)?;
        if !value.is_finite() {
            return Err(ExpressionError::Overflow);
        }
        Value::new(value, Unit::Scalar)
    }

    fn identifier(&mut self) -> Result<Value, ExpressionError> {
        let name = self.take_ident().ok_or(ExpressionError::Invalid)?;
        let before = self.pos;
        self.skip_space();
        if self.peek_char() == Some('(') {
            let lower = name.to_ascii_lowercase();
            if !is_function(&lower) {
                return Err(ExpressionError::UnknownFunction(name));
            }
            self.pos += 1;
            let previous = self.call_args;
            self.call_args = true;
            let args = self.function_args();
            self.call_args = previous;
            let args = args?;
            call_function(&lower, &name, args)
        } else {
            self.pos = before;
            if name.eq_ignore_ascii_case("pi") {
                Value::new(PI, Unit::Scalar)
            } else if let Some(value) = self.variables.get(&name).copied() {
                Ok(value)
            } else {
                // A bare word followed by another bare word is prose, not an unknown name; keeping
                // that an invalid expression preserves the old field reading of "not a number".
                self.skip_space();
                let next = self.peek_char();
                if matches!(next, None | Some(';'))
                    || next.is_some_and(|character| character.is_alphanumeric() || character == '_')
                {
                    return Err(ExpressionError::Invalid);
                }
                Err(ExpressionError::UnknownVariable(name))
            }
        }
    }

    fn function_args(&mut self) -> Result<Vec<Value>, ExpressionError> {
        let mut args = Vec::new();
        self.skip_space();
        if self.peek_char() == Some(')') {
            self.pos += 1;
            return Ok(args);
        }
        loop {
            if args.len() >= MAX_ARGUMENTS {
                return Err(ExpressionError::TooMany);
            }
            let value = self.expr()?;
            args.push(value);
            self.skip_space();
            match self.peek_char() {
                Some(',') | Some(';') => {
                    self.pos += 1;
                    self.skip_space();
                }
                Some(')') => {
                    self.pos += 1;
                    return Ok(args);
                }
                _ => return Err(ExpressionError::Invalid),
            }
        }
    }

    fn parse_unit_token(&mut self) -> Result<Unit, ExpressionError> {
        self.skip_space();
        let start = self.pos;
        if self.peek_char() == Some('°') {
            self.pos += '°'.len_utf8();
        } else {
            let mut found = false;
            while let Some(character) = self.peek_char() {
                if character.is_alphabetic() || character.is_ascii_digit() || character == '²' || character == '_' {
                    self.pos += character.len_utf8();
                    found = true;
                } else {
                    break;
                }
            }
            if !found {
                return Err(ExpressionError::Invalid);
            }
        }
        let word = self.source.get(start..self.pos).unwrap_or("");
        Unit::parse(word).ok_or_else(|| ExpressionError::UnknownUnit(word.to_owned()))
    }

    fn at_unit_start(&self) -> bool {
        self.peek_char().is_some_and(|character| character.is_alphabetic() || character == '°')
    }

    fn peek_keyword(&self, keyword: &str) -> bool {
        let Some(rest) = self.source.get(self.pos..) else {
            return false;
        };
        let Some(head) = rest.get(..keyword.len()) else {
            return false;
        };
        if !head.eq_ignore_ascii_case(keyword) {
            return false;
        }
        let after = rest.get(keyword.len()..).and_then(|tail| tail.chars().next());
        !after.is_some_and(|character| character.is_alphanumeric() || character == '_')
    }

    fn consume_keyword(&mut self, keyword: &str) -> bool {
        if self.peek_keyword(keyword) {
            self.pos += keyword.len();
            true
        } else {
            false
        }
    }

    fn take_ident(&mut self) -> Option<String> {
        let start = self.pos;
        let first = self.peek_char()?;
        if !(first.is_ascii_alphabetic() || first == '_') {
            return None;
        }
        self.pos += first.len_utf8();
        while let Some(character) = self.peek_char() {
            if character.is_ascii_alphanumeric() || character == '_' {
                self.pos += character.len_utf8();
            } else {
                break;
            }
        }
        self.source.get(start..self.pos).map(str::to_owned)
    }

    fn skip_space(&mut self) {
        while let Some(character) = self.peek_char() {
            if character.is_whitespace() {
                self.pos += character.len_utf8();
            } else {
                break;
            }
        }
    }

    fn peek_char(&self) -> Option<char> {
        self.source.get(self.pos..)?.chars().next()
    }

    fn peek_after_char(&self) -> Option<char> {
        let rest = self.source.get(self.pos..)?;
        let mut chars = rest.chars();
        let _ = chars.next()?;
        chars.next()
    }

    fn char_len(&self) -> usize {
        self.peek_char().map_or(0, char::len_utf8)
    }

    fn at_end(&self) -> bool {
        self.pos >= self.source.len()
    }

    fn at_statement_end(&self) -> bool {
        self.at_end() || self.peek_char() == Some(';')
    }

    fn enter(&mut self) -> Result<(), ExpressionError> {
        if self.depth >= MAX_DEPTH {
            return Err(ExpressionError::TooDeep);
        }
        self.depth = self.depth.saturating_add(1);
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn scalar(source: &str) -> f64 {
        evaluate_value(source).expect("evaluates").in_unit(Unit::Scalar).expect("scalar")
    }

    #[test]
    fn arithmetic_precedence_comma_and_exponent() {
        assert_eq!(scalar("1000/2-18"), 482.0);
        assert_eq!(scalar("(12+8)*2"), 40.0);
        assert_eq!(scalar("2*(3+4)-5"), 9.0);
        assert_eq!(scalar("-(1.5+2.5)"), -4.0);
        assert_eq!(scalar("1+2*3"), 7.0);
        assert_eq!(scalar("2^3^2"), 512.0, "exponent is right-associative");
        assert_eq!(scalar("-2^2"), -4.0);
        assert_eq!(scalar("1,5"), 1.5);
        assert_eq!(scalar("1.5e2 + 2.5e-1"), 150.25);
        assert_eq!(scalar("50%"), 0.5);
        assert_eq!(scalar("200 * 15%"), 30.0);
    }

    #[test]
    fn functions_constants_and_explicit_angles() {
        assert_eq!(scalar("sqrt(9)"), 3.0);
        assert_eq!(scalar("abs(-3.5)"), 3.5);
        assert_eq!(scalar("min(4, 7, 2)"), 2.0);
        assert_eq!(scalar("max(4, 7, 2)"), 7.0);
        assert_eq!(scalar("floor(2.9)"), 2.0);
        assert_eq!(scalar("ceil(2.1)"), 3.0);
        assert_eq!(scalar("round(2.5)"), 3.0);
        assert_eq!(scalar("pow(3, 4)"), 81.0);
        assert_eq!(scalar("3^4"), 81.0);
        assert!((scalar("sin(90 deg)") - 1.0).abs() < 1e-12);
        assert!((scalar("cos(pi rad)") + 1.0).abs() < 1e-12);
        assert!((scalar("sin((pi/2) rad)") - 1.0).abs() < 1e-12);
        assert!((scalar("tan(45 deg)") - 1.0).abs() < 1e-12);
        assert_eq!(evaluate_value("sin(30)"), Err(ExpressionError::AngleUnitRequired));
    }

    #[test]
    fn units_and_explicit_conversions() {
        assert_eq!(evaluate_value("10 mm").unwrap().format(), "10 mm");
        assert_eq!(evaluate_value("1.5 cm").unwrap().in_unit(Unit::Mm).unwrap(), 15.0);
        assert_eq!(evaluate_value("1 m to cm").unwrap().format(), "100 cm");
        assert_eq!(evaluate_value("1500 mm to m").unwrap().format(), "1.5 m");
        assert_eq!(evaluate_value("1 m + 500 mm").unwrap().in_unit(Unit::Cm).unwrap(), 150.0);
        assert_eq!(evaluate_value("2 cm * 3 cm").unwrap().in_unit(Unit::Cm2).unwrap(), 6.0);
        assert_eq!(evaluate_value("2 cm * 3").unwrap().in_unit(Unit::Mm).unwrap(), 60.0);
        assert_eq!(evaluate_value("120 mm / 3").unwrap().format(), "40 mm");
        assert_eq!(evaluate_value("1 m / 20 cm").unwrap().format(), "5");
        assert_eq!(evaluate_value("sqrt(4 cm2)").unwrap().in_unit(Unit::Cm).unwrap(), 2.0);
        assert!((evaluate_value("90 deg to rad").unwrap().number() - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        assert!((evaluate_value("pi rad to deg").unwrap().number() - 180.0).abs() < 1e-12);
        assert_eq!(evaluate_value("1 m to deg"), Err(ExpressionError::UnitMismatch));
        assert_eq!(evaluate_value("1 mm + 1 deg"), Err(ExpressionError::UnitMismatch));
        assert_eq!(evaluate_value("10 nope"), Err(ExpressionError::UnknownUnit("nope".to_owned())));
        assert_eq!(evaluate_value("10 mm to nope"), Err(ExpressionError::UnknownUnit("nope".to_owned())));
    }

    #[test]
    fn statements_variables_and_steps() {
        let evaluation = evaluate("a = 100; b = 2 * a; b + 5").unwrap();
        assert_eq!(evaluation.results.len(), 3);
        assert_eq!(evaluation.result().unwrap().format(), "205");
        assert_eq!(evaluation.variables.get("a").unwrap().format(), "100");
        assert_eq!(evaluation.variables.get("b").unwrap().format(), "200");
        assert_eq!(evaluation.steps, vec!["a = 100", "b = 200", "b + 5 = 205"]);

        let with_input = evaluate_with(
            "width * depth",
            &[
                ("width".to_owned(), evaluate_value("1.2 m").unwrap()),
                ("depth".to_owned(), evaluate_value("600 mm").unwrap()),
            ],
        )
        .unwrap();
        assert_eq!(with_input.result().unwrap().format(), "0.72 m²");
    }

    #[test]
    fn errors_are_typed_and_never_nan_or_panic() {
        assert_eq!(evaluate_value("3/0"), Err(ExpressionError::DivideByZero));
        assert_eq!(evaluate_value("0^-1"), Err(ExpressionError::DivideByZero));
        assert_eq!(evaluate_value("1e308 * 10"), Err(ExpressionError::Overflow));
        assert_eq!(evaluate_value("sqrt(-1)"), Err(ExpressionError::Domain));
        assert_eq!(evaluate_value("(-2)^0.5"), Err(ExpressionError::Domain));
        assert_eq!(evaluate_value("nope(2)"), Err(ExpressionError::UnknownFunction("nope".to_owned())));
        assert_eq!(evaluate_value("missing + 1"), Err(ExpressionError::UnknownVariable("missing".to_owned())));
        assert_eq!(evaluate_value("sqrt(1, 2)"), Err(ExpressionError::Arguments));
        assert_eq!(evaluate_value("2+"), Err(ExpressionError::Invalid));
        assert_eq!(evaluate_value("not a number"), Err(ExpressionError::Invalid));
        assert_eq!(evaluate_value("2^2000"), Err(ExpressionError::Overflow));
    }

    #[test]
    fn hostile_input_is_bounded() {
        let long = "1+".repeat(MAX_INPUT_BYTES);
        assert_eq!(evaluate_value(&long), Err(ExpressionError::TooLong));
        let deep = format!("{}1{}", "(".repeat(MAX_DEPTH + 2), ")".repeat(MAX_DEPTH + 2));
        assert_eq!(evaluate_value(&deep), Err(ExpressionError::TooDeep));
        let many = std::iter::repeat_n("1", MAX_STATEMENTS + 1).collect::<Vec<_>>().join(";");
        assert_eq!(evaluate_value(&many), Err(ExpressionError::TooMany));
        assert_eq!(evaluate_value("1e999999999999999999999999999999"), Err(ExpressionError::Overflow));
        assert_eq!(evaluate_value(""), Err(ExpressionError::Invalid));
        assert_eq!(evaluate_value("   "), Err(ExpressionError::Invalid));
        assert!(evaluate_value("2^\u{2212}").is_err());
    }

    #[test]
    fn formatting_trims_and_scales() {
        assert_eq!(evaluate_value("1.5 + 1.5").unwrap().format(), "3");
        assert_eq!(evaluate_value("0.1 + 0.2").unwrap().format(), "0.3");
        assert_eq!(evaluate_value("-0.0001 + 0.0001").unwrap().format(), "0");
        assert_eq!(evaluate_value("1 m").unwrap().format(), "1 m");
        assert_eq!(evaluate_value("1 m2").unwrap().format(), "1 m²");
    }
}
