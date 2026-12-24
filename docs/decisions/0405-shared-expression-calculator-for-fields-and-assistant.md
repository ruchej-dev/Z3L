# 0405. One shared expression calculator serves numeric fields and the assistant

- Status: Accepted
- Date: 2026-12-23

## Context

Numeric fields already evaluated a typed expression (`+ - * /`, parentheses, unary minus, decimal
comma, exponent notation) through a private parser in `crates/ui/src/scrub.rs` (U138, U206). The
owner asked for an assistant calculator for dimensions, cutting layouts, areas, angles and
percentages instead of mental arithmetic, and clarified that the field evaluator and the
assistant calculator are one tool: a second parser would drift in grammar, precision and error
wording.

## Decision

1. **One evaluator in `units`.** The parser moves to `crates/units/src/expression.rs` (L0, no UI or
   engine dependency, pure Rust, no new crate). It exposes `evaluate`/`evaluate_with`,
   `evaluate_value`, the `Value`, `Unit`, `Dimension`, `Evaluation` and typed `ExpressionError`
   API. `Scrub::parse` wrappers and the MCP/assistant `calculate` tool both call this evaluator.
2. **One extended grammar.** Arithmetic `+ - * / ^`, unary signs, parentheses, decimal dot/comma and
   exponent notation, postfix `%`, functions `sqrt/abs/min/max/floor/ceil/round/pow` and
   `sin/cos/tan` requiring an explicit angle unit, constant `pi`, units `mm/cm/m`, `mm2/cm2/m2`,
   `deg/rad` with explicit `to` conversions, and `;`-separated expressions/assignments with named
   variables and listed inputs in one call. Results carry a formatted value, unit, variables and
   readable steps.
3. **Bounded hostile input.** Input length, nesting depth, statement/variable/argument counts and
   exponent magnitude are capped; evaluation returns typed errors for division by zero, overflow,
   non-finite/domain results, unknown functions/variables/units, unit mismatches and bad arity.
   There are no `unwrap`/`expect`/`panic` paths on input.
4. **Same words in both languages.** `units` returns typed errors; the field maps them to
   `text::Message` through `ui::expression_error`, and the MCP tool maps the same variants through
   the same message table (`en` default, `ru` optional). A refusal sentence is therefore identical
   between field and tool in both languages.
5. **Assistant integration.** `calculate` is published by the MCP tool server, attached channel,
   reads door and OpenAI wire schema, routed through `Call::Calculate` (ACP reaches it through the
   bridge's tool list), and the assistant system prompt makes it mandatory for dimension
   arithmetic, layouts, areas, angles and percentages.

## Consequences

- `crates/ui/src/scrub.rs` keeps field behaviour and filters (`expression_text` accepts functions,
  units, operators and percentage; `1ю5`/`1б5` still become `1.5`), preserves every U138 length and
  degree refusal, and gains no parser of its own.
- `crates/mcp/src/{tools,server,reads,channel,openai,lib}.rs` and `app/src/{main,cli/served}.rs`
  route `calculate`; `crates/text/src/messages.rs` adds the shared EN/RU refusals.
- The calculator does not become a document expression language: it is a UI/assistant evaluation
  boundary, not stored data, and does not change the document schema or substitute for the
  prototype formula surface.
