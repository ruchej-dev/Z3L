//! The command line's unit echo: every parameter with the unit its schema names.
//!
//! The schema already annotates every `Length`, `Degrees` and `Placement` field with its unit
//! (J19, ADR 0195); this module reads that one annotation and expands a step's parameters into
//! lines a recipe author can read before a run. It also catches the two mistakes the kitchen
//! session made: a value past the scene's physical bound (a micrometre number in a placement, or
//! the reverse) and a light face or aim point that is 1000× too small.
//!
//! Changes when: a command gains a unit-bearing field or a physical bound changes.

use model::{LightSize, MAX_CONTOUR_COORDINATE, MAX_PLACEMENT_COORDINATE_MM, PlacementError};
use serde_json::{Map, Value};

use crate::commands::CommandSpec;

/// How deep a schema chain may resolve before it stops; our own schemas stay far below this, and
/// the bound keeps a malformed schema from recursing without end.
const MAX_SCHEMA_DEPTH: usize = 32;

/// The smallest magnitude an aim target can have before it looks like millimetres in a micrometre
/// field: 10 mm, the smallest light face as well.
const AIM_SUSPICION_MICROMETRES: f64 = 10_000.0;

/// One parameter of a command as the echo prints it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamLine {
    /// Dotted path of the field, e.g. `placement.translation` or `target`.
    pub path: String,
    /// The field, expanded with its unit and, for a physical value, its alternate unit.
    pub text: String,
    /// The unit name the field carries, when it is physical or a quaternion.
    pub unit: Option<&'static str>,
}

/// What the echo of one command's parameters found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParamEcho {
    /// One line per parameter, in schema order.
    pub lines: Vec<ParamLine>,
    /// Values that look like a unit mistake but are inside the physical bound.
    pub warnings: Vec<String>,
    /// Values past a physical bound; the step must refuse and name both units.
    pub refusals: Vec<String>,
}

impl ParamEcho {
    /// The unit names by dotted path, for an example report.
    pub fn units(&self) -> Map<String, Value> {
        let mut units = Map::new();
        for line in &self.lines {
            if let Some(unit) = line.unit {
                units.insert(line.path.clone(), Value::from(unit));
            }
        }
        units
    }
}

/// Echoes one command's parameters against the schema its parser uses.
pub fn echo_params(spec: &CommandSpec, params: &Value) -> ParamEcho {
    let root = spec.params_schema();
    let mut walker = Walker { root: &root, out: ParamEcho::default() };
    walker.value("", &root, params, None, Context::None, 0);
    walker.out
}

/// The unit a field carries, as the schema names it and as the echo converts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnitKind {
    /// Floating-point millimetres, the placement translation's unit.
    Millimetres,
    /// Integer micrometres, every `Length` field.
    Micrometres,
    /// Integer millidegrees, every `Degrees` field.
    Millidegrees,
    /// A placement's rotation: a unit quaternion `[x, y, z, w]`, not an angle.
    Quaternion,
}

impl UnitKind {
    fn from_schema(name: &str) -> Option<Self> {
        match name {
            "millimetres" => Some(Self::Millimetres),
            "micrometres" => Some(Self::Micrometres),
            "millidegrees" => Some(Self::Millidegrees),
            _ => None,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Millimetres => "millimetres",
            Self::Micrometres => "micrometres",
            Self::Millidegrees => "millidegrees",
            Self::Quaternion => "unit quaternion",
        }
    }
}

/// What a field is inside, so the checks know a light face from a length dimension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Context {
    None,
    Placement,
    PlacementTranslation,
    LightSize,
}

struct Walker<'a> {
    root: &'a Value,
    out: ParamEcho,
}

impl Walker<'_> {
    fn value(
        &mut self,
        path: &str,
        schema: &Value,
        value: &Value,
        inherited: Option<UnitKind>,
        context: Context,
        depth: usize,
    ) {
        if depth > MAX_SCHEMA_DEPTH {
            return;
        }
        let ref_name = reference_name(schema);
        let resolved = resolve_schema(self.root, schema, 0);
        let unit = resolved.get("unit").and_then(Value::as_str).and_then(UnitKind::from_schema).or(inherited);
        let context = match ref_name {
            Some("Placement") => Context::Placement,
            Some("LightSize") => Context::LightSize,
            _ => context,
        };
        let leaf_name = path.rsplit('.').next().unwrap_or(path);
        if leaf_name == "rotation" && is_quaternion(value) {
            self.push_line(path, value, Some(UnitKind::Quaternion), context);
            return;
        }
        if let Some(variants) = resolved.get("oneOf").and_then(Value::as_array)
            && let Some(chosen) = choose_variant(variants, value)
        {
            self.value(path, chosen, value, unit, context, depth.saturating_add(1));
            return;
        }
        if let Some(properties) = resolved.get("properties").and_then(Value::as_object)
            && let Some(object) = value.as_object()
        {
            for (key, child_schema) in properties {
                let Some(child_value) = object.get(key) else { continue };
                let child_path = join(path, key);
                let child_inherited =
                    if matches!(context, Context::Placement) && key == "rotation" { None } else { unit };
                let child_context = match (context, key.as_str()) {
                    (Context::Placement, "translation") => Context::PlacementTranslation,
                    _ => context,
                };
                self.value(&child_path, child_schema, child_value, child_inherited, child_context, depth + 1);
            }
            return;
        }
        if let Some(items) = resolved.get("items")
            && let Some(array) = value.as_array()
        {
            let item_schema = resolve_schema(self.root, items, 0);
            let item_unit = item_schema.get("unit").and_then(Value::as_str).and_then(UnitKind::from_schema).or(unit);
            let collection = item_schema.get("properties").is_some() || item_schema.get("oneOf").is_some();
            if collection {
                for (index, item) in array.iter().enumerate() {
                    let child_path = format!("{path}[{index}]");
                    self.value(&child_path, items, item, unit, context, depth + 1);
                }
            } else {
                self.push_line(path, value, item_unit, context);
            }
            return;
        }
        self.push_line(path, value, unit, context);
    }

    fn push_line(&mut self, path: &str, value: &Value, unit: Option<UnitKind>, context: Context) {
        let raw = compact(value);
        let numbers = numbers_of(value);
        let text = match unit {
            Some(UnitKind::Millimetres) => {
                let converted = numbers.as_ref().map(|values| convert(values, 1_000.0)).unwrap_or_default();
                format!("{path} = {raw} mm (millimetres; {converted} µm)")
            }
            Some(UnitKind::Micrometres) => {
                let converted = numbers.as_ref().map(|values| convert(values, 0.001)).unwrap_or_default();
                format!("{path} = {raw} µm (micrometres; {converted} mm)")
            }
            Some(UnitKind::Millidegrees) => {
                let converted = numbers.as_ref().map(|values| convert(values, 0.001)).unwrap_or_default();
                format!("{path} = {raw} millidegrees ({converted}°)")
            }
            Some(UnitKind::Quaternion) => {
                format!("{path} = {raw} (unit quaternion [x, y, z, w], not degrees)")
            }
            None => format!("{path} = {raw}"),
        };
        let unit_name = unit.map(UnitKind::name);
        self.out.lines.push(ParamLine { path: path.to_owned(), text, unit: unit_name });
        if let Some(numbers) = numbers {
            self.check(path, value, &raw, &numbers, unit, context);
        }
    }

    fn check(
        &mut self,
        path: &str,
        value: &Value,
        raw: &str,
        numbers: &[f64],
        unit: Option<UnitKind>,
        context: Context,
    ) {
        match unit {
            Some(UnitKind::Millimetres) if matches!(context, Context::PlacementTranslation) => {
                for (axis, coordinate) in ["x", "y", "z"].into_iter().zip(numbers) {
                    if coordinate.abs() > MAX_PLACEMENT_COORDINATE_MM {
                        let error = PlacementError::TranslationOutOfRange {
                            axis,
                            value_mm: *coordinate,
                            max_mm: MAX_PLACEMENT_COORDINATE_MM,
                            max_micrometres: MAX_CONTOUR_COORDINATE.micrometres(),
                        };
                        self.out.refusals.push(format!("{path}: {error}"));
                    }
                }
            }
            Some(UnitKind::Micrometres) => {
                let max = MAX_CONTOUR_COORDINATE.micrometres() as f64;
                if let Some((index, offending)) =
                    numbers.iter().copied().enumerate().find(|(_, value)| value.abs() > max)
                {
                    let field = if numbers.len() > 1 { format!("{path}[{index}]") } else { path.to_owned() };
                    self.out.refusals.push(format!(
                        "{field} = {offending} µm is outside the physical bound of {} mm ({} µm): a \
                         Length field is in micrometres, while a Placement translation is in millimetres \
                         (1000× apart)",
                        MAX_CONTOUR_COORDINATE.millimetres_f64(),
                        MAX_CONTOUR_COORDINATE.micrometres()
                    ));
                }
                if matches!(context, Context::LightSize) {
                    self.check_light_face(path, value, numbers);
                }
                let leaf = path.rsplit('.').next().unwrap_or(path);
                if (leaf == "target" || leaf == "look_at")
                    && numbers.iter().any(|value| *value != 0.0)
                    && numbers.iter().all(|value| value.abs() < AIM_SUSPICION_MICROMETRES)
                {
                    let converted = convert(numbers, 0.001);
                    self.out.warnings.push(format!(
                        "{path} = {raw} µm (micrometres; {converted} mm) looks 1000× too small for an aim \
                         point: an aim target is in micrometres, while a Placement translation is in \
                         millimetres — multiply a millimetre point by 1000"
                    ));
                }
            }
            _ => {}
        }
    }

    fn check_light_face(&mut self, path: &str, value: &Value, numbers: &[f64]) {
        let Some(offending) = numbers.first().copied() else {
            return;
        };
        let min = LightSize::MIN.micrometres() as f64;
        let max = LightSize::MAX.micrometres() as f64;
        if offending >= min && offending <= max {
            return;
        }
        let raw = compact(value);
        let bound = if offending < min { LightSize::MIN } else { LightSize::MAX };
        let side = if offending < min { "minimum" } else { "maximum" };
        self.out.refusals.push(format!(
            "{path} = {raw} µm ({} mm) is outside the light face {side} of {} mm ({} µm): a Length field is \
             in micrometres, while a Placement translation is in millimetres — a millimetre value is \
             multiplied by 1000 to reach micrometres",
            format_number(offending / 1_000.0),
            bound.millimetres_f64(),
            bound.micrometres()
        ));
    }
}

/// Whether the value is a four-number quaternion array.
fn is_quaternion(value: &Value) -> bool {
    value.as_array().is_some_and(|items| items.len() == 4 && items.iter().all(Value::is_number))
}

/// The four numbers of a scalar or an array, when every entry is a number.
fn numbers_of(value: &Value) -> Option<Vec<f64>> {
    match value {
        Value::Number(number) => number.as_f64().map(|number| vec![number]),
        Value::Array(items) => items.iter().map(Value::as_f64).collect(),
        _ => None,
    }
}

/// Formats each number after one unit conversion, comma separated.
fn convert(values: &[f64], factor: f64) -> String {
    values.iter().map(|value| format_number(value * factor)).collect::<Vec<_>>().join(", ")
}

fn format_number(value: f64) -> String {
    if !value.is_finite() {
        return "?".to_owned();
    }
    let rounded = (value * 1_000.0).round() / 1_000.0;
    if rounded == 0.0 { "0".to_owned() } else { format!("{rounded}") }
}

fn compact(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned())
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() { key.to_owned() } else { format!("{path}.{key}") }
}

/// The final segment of a `$ref`, or `None` when the schema node is not a reference.
fn reference_name(schema: &Value) -> Option<&str> {
    schema.get("$ref").and_then(Value::as_str).and_then(|reference| reference.rsplit('/').next())
}

/// Resolves a `$ref` against `$defs`, keeping the referencing node's annotations (`unit` above
/// all) on top of the referenced schema.
fn resolve_schema(root: &Value, schema: &Value, depth: usize) -> Value {
    if depth > MAX_SCHEMA_DEPTH {
        return Value::Null;
    }
    let Some(reference) = schema.get("$ref").and_then(Value::as_str) else { return schema.clone() };
    let mut resolved = reference
        .strip_prefix("#/$defs/")
        .and_then(|name| root.get("$defs").and_then(|defs| defs.get(name)))
        .map(|target| resolve_schema(root, target, depth.saturating_add(1)))
        .unwrap_or(Value::Null);
    if let (Some(extra), Some(object)) = (schema.as_object(), resolved.as_object_mut()) {
        for (key, value) in extra {
            if key != "$ref" {
                object.insert(key.clone(), value.clone());
            }
        }
    }
    resolved
}

/// Picks the one `oneOf` variant a tagged value names, by a `const` property or the value itself.
fn choose_variant<'a>(variants: &'a [Value], value: &Value) -> Option<&'a Value> {
    if let Some(text) = value.as_str() {
        return variants.iter().find(|variant| variant.get("const").and_then(Value::as_str) == Some(text));
    }
    let Some(object) = value.as_object() else { return variants.first() };
    for variant in variants {
        let Some(properties) = variant.get("properties").and_then(Value::as_object) else { continue };
        for (key, property) in properties {
            if let Some(constant) = property.get("const")
                && object.get(key) == Some(constant)
            {
                return Some(variant);
            }
        }
    }
    variants.first()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use serde_json::json;

    use super::*;
    use crate::CommandRegistry;

    fn echo(id: &str, params: Value) -> ParamEcho {
        let registry = CommandRegistry::new();
        let spec = registry.get(id).expect("a registered command");
        echo_params(spec, &params)
    }

    #[test]
    fn the_echo_names_the_unit_of_a_placement_and_every_length_field() {
        let placement = echo(
            "node.placement.set",
            json!({
                "node": 2,
                "placement": {"translation": [2100.0, 4300.0, 1550.0], "rotation": [0.0, 0.0, 0.0, 1.0]}
            }),
        );
        let translation = placement.lines.iter().find(|line| line.path == "placement.translation").expect("a line");
        assert_eq!(translation.unit, Some("millimetres"));
        assert!(translation.text.contains("mm (millimetres"), "{}", translation.text);
        assert!(translation.text.contains("2100000"), "the alternate unit is shown: {}", translation.text);
        let rotation = placement.lines.iter().find(|line| line.path == "placement.rotation").expect("a rotation");
        assert_eq!(rotation.unit, Some("unit quaternion"));
        assert!(rotation.text.contains("not degrees"), "{}", rotation.text);

        let aim = echo("camera.aim.set", json!({"camera": 5, "target": [0, 0, 500000]}));
        let target = aim.lines.iter().find(|line| line.path == "target").expect("target line");
        assert_eq!(target.unit, Some("micrometres"));
        assert!(target.text.contains("500000") && target.text.contains("500 mm"), "{}", target.text);

        let light = echo(
            "light.params.set",
            json!({
                "light": 6, "kind": "area", "color": [1.0, 0.98, 0.95], "intensity": 40.0,
                "size": {"width": 1200000, "height": 1400000}
            }),
        );
        let width = light.lines.iter().find(|line| line.path == "size.width").expect("a light face side");
        assert_eq!(width.unit, Some("micrometres"));
        assert!(width.text.contains("1200 mm"), "{}", width.text);

        let profile = echo(
            "panel.edge_profile.set",
            json!({
                "panel": 2,
                "target": {"kind": "edge", "source": {"kind": "rect", "edge": 1}},
                "profile": {"kind": "roundover", "top_radius": 3000, "bottom_radius": 0}
            }),
        );
        let radius = profile.lines.iter().find(|line| line.path == "profile.top_radius").expect("a radius");
        assert_eq!(radius.unit, Some("micrometres"));
        assert!(radius.text.contains("3000 µm") && radius.text.contains("3 mm"), "{}", radius.text);
    }

    #[test]
    fn a_misplaced_by_1000_value_is_named_with_both_units() {
        // A micrometre value written into a placement's millimetre translation is 1000× past the
        // 1 km scene bound and is refused with both unit names.
        let placement = echo(
            "node.placement.set",
            json!({
                "node": 2,
                "placement": {"translation": [2300000.0, 4300000.0, 1550000.0], "rotation": [0.0, 0.0, 0.0, 1.0]}
            }),
        );
        assert!(!placement.refusals.is_empty(), "a past-bound translation is refused");
        let refusal = placement.refusals.join(" ");
        assert!(refusal.contains("millimetres") && refusal.contains("micrometres"), "{refusal}");
        assert!(refusal.contains("2300000"), "{refusal}");

        // A millimetre point written into a micrometre aim target is 1000× too small and warned.
        let aim = echo("camera.aim.set", json!({"camera": 5, "target": [2300, 4300, 1550]}));
        assert!(aim.refusals.is_empty(), "a tiny aim point is a warning, not a past-bound refusal");
        let warning = aim.warnings.join(" ");
        assert!(warning.contains("millimetres") && warning.contains("micrometres"), "{warning}");
        assert!(warning.contains("1000"), "{warning}");

        // A light face written in millimetres is 1000× below its 10 mm minimum.
        let light = echo(
            "light.params.set",
            json!({
                "light": 6, "kind": "area", "color": [1.0, 1.0, 1.0], "intensity": 40.0,
                "size": {"width": 1200, "height": 1400}
            }),
        );
        assert!(!light.refusals.is_empty(), "a 1.2 mm face is refused");
        let refusal = light.refusals.join(" ");
        assert!(refusal.contains("micrometres") && refusal.contains("millimetres"), "{refusal}");
        assert!(refusal.contains("1200") && refusal.contains("10000"), "{refusal}");
    }

    #[test]
    fn the_echo_visits_nested_one_of_variants_and_arrays() {
        let projection = echo(
            "camera.projection.set",
            json!({"camera": 5, "projection": {"kind": "orthographic", "height": 500000}}),
        );
        let height = projection.lines.iter().find(|line| line.path == "projection.height").expect("a height");
        assert_eq!(height.unit, Some("micrometres"));
        let fov =
            echo("camera.projection.set", json!({"camera": 5, "projection": {"kind": "perspective", "fov_y": 44000}}));
        let fov_y = fov.lines.iter().find(|line| line.path == "projection.fov_y").expect("a field of view");
        assert_eq!(fov_y.unit, Some("millidegrees"));
        assert!(fov_y.text.contains("44°"), "{}", fov_y.text);
    }
}
