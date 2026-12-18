//! Whether a K3 node's stored name can be its identity, decided from the geometry beside it (I8).
//!
//! The programme can store a name that is false for the node it names — a 38 mm worktop called
//! `Карниз` or `Цоколь`, a 98 mm block called `Задняя стенка`, a group called `81_1` — and the file
//! states no second name to correct it with. The geometry does: a panel's position code says whether
//! it is an upright, a shelf or a wall, its sizes say whether it is a broad sheet or a narrow strip,
//! its thickness says whether it is a back, and the node's kind says whether it is a panel, a solid, a
//! group, a drilling or a guide at all.
//!
//! So a stored name is read as a **claim** in the shop's standard part vocabulary — the same short
//! list the block binding uses (`docs/domain/k3-file.md` › *Which element names a part*) — and a
//! claim that cannot hold for the geometry contradicts it. A shop's own word outside that list makes
//! no claim and stays (`Other`); the words the reader may keep are never rewritten into a different
//! brand or appliance, and a material's name is not touched here.
//!
//! Changes when: a standard part word is added to the vocabulary, or a geometric fact it claims
//! changes.

use model::ClassCode;

use crate::plan::{Planned, PlannedKind};

/// The class code of a board whose position code is an upright (K3 position 11).
const UPRIGHT: u32 = 101_000;
/// The class code of a board whose position code is a shelf (K3 position 12).
const SHELF: u32 = 101_100;
/// The class code of a board whose position code is a wall (K3 position 13 or 14).
const WALL: u32 = 101_200;

/// How many times the narrower in-plane side a back wall's thickness may be before the panel is a
/// block rather than a sheet, when the load is multiplied by this number: a 4 to 19 mm back is thin
/// against a side of tens of centimetres, a 98 mm block against 314 mm is not.
const WALL_SHEET: i64 = 4;

/// How many times longer than it is wide a panel named a trim strip (`Цоколь`, `Карниз`) must be:
/// a plinth or a cornice board is a long narrow strip, a 1380 × 600 mm worktop is not a trim.
const TRIM_ASPECT: i64 = 4;

/// What a K3 standard name claims the node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Claim {
    /// A fabrication record — a blank, a band, a hole — that is never a node of its own.
    Never,
    /// A group of parts (`Группа …`), which must be a container.
    Group,
    /// A fixing line (`Линия …`), which must be a drilling or a guide.
    Line,
    /// A bought fastener, which is not a panel or a container.
    Fastener,
    /// A product word (`Шкаф`, `Стол`, `Корпус`), which is not a part or a line.
    ProductWord,
    /// An upright board (`Стойка`, `Стенка боковая`, `Боковина`).
    Upright,
    /// A shelf-like board (`Полка`, `Дно`, `Крышка`, `Горизонт`, `Перемычка`, `Пол`).
    Shelf,
    /// A back or wall sheet (`Задняя стенка`, `Стеновая панель`).
    Wall,
    /// A narrow trim strip (`Цоколь`, `Карниз`).
    Trim,
    /// A word outside the standard vocabulary: the shop's own name, kept.
    Other,
}

/// What the shop's standard word in `name` claims, lower-cased and trimmed.
fn claim(name: &str) -> Claim {
    let text = name.trim().to_lowercase();
    if text.is_empty() {
        return Claim::Other;
    }
    let word = |prefix: &str| {
        text == prefix || text.strip_prefix(prefix).is_some_and(|rest| rest.starts_with(' ') || rest.starts_with(','))
    };
    let starts = |prefix: &str| text.starts_with(prefix);
    if text == "полотно панели" || text == "кромка" || text == "отверстие" {
        return Claim::Never;
    }
    if starts("группа ") {
        return Claim::Group;
    }
    if starts("линия ") {
        return Claim::Line;
    }
    for fastener in ["саморез", "конфирмат", "гвоздь", "винт", "шкант", "эксцентрик", "дюбель", "полкодержатели"]
    {
        if word(fastener) {
            return Claim::Fastener;
        }
    }
    if starts("уголок пластик") {
        return Claim::Fastener;
    }
    for product in ["шкаф", "стол", "корпус", "тумба", "ниша", "кухня"] {
        if word(product) {
            return Claim::ProductWord;
        }
    }
    if word("стойка") || word("боковина") || starts("стенка боковая ") || starts("фасадная стойка")
    {
        return Claim::Upright;
    }
    if word("полка") || word("дно") || word("крышка") || word("горизонт") || word("перемычка") || text == "пол"
    {
        return Claim::Shelf;
    }
    if starts("задняя стенка") || starts("стеновая панель") {
        return Claim::Wall;
    }
    if word("цоколь") || word("карниз") {
        return Claim::Trim;
    }
    Claim::Other
}

/// Whether the stored `name` contradicts the geometry of `node`.
///
/// An empty or machine-like name is the caller's own check (`model::naming::machine_like`); this
/// answers only a name that says something the geometry refuses.
pub(crate) fn contradicts(name: &str, node: &Planned) -> bool {
    let is_panel = matches!(node.kind, PlannedKind::Panel { .. });
    let is_container = matches!(node.kind, PlannedKind::Component | PlannedKind::Product { .. });
    let is_line = matches!(node.kind, PlannedKind::Drilling { .. } | PlannedKind::Guide { .. });
    match claim(name) {
        Claim::Never => true,
        Claim::Group => !is_container,
        Claim::Line => !is_line,
        Claim::Fastener => is_panel || is_container,
        Claim::ProductWord => !is_container,
        Claim::Upright => !panel_has(node, UPRIGHT),
        Claim::Shelf => !panel_has(node, SHELF),
        Claim::Wall => !panel_has(node, WALL) || !wall_is_a_sheet(node),
        Claim::Trim => !trim_is_a_strip(node),
        Claim::Other => false,
    }
}

/// Whether `node` is a panel whose stored position names `class` as one of the panel kinds.
///
/// A panel with no position code is not a contradiction: the file states no kind, and the name's
/// claim is not disproved by silence.
fn panel_has(node: &Planned, class: u32) -> bool {
    if !matches!(node.kind, PlannedKind::Panel { .. }) {
        return false;
    }
    match node.class {
        Some(own) => ClassCode::from_code(class) == Some(own),
        None => true,
    }
}

/// Whether the panel's thickness is thin against its narrower in-plane side, as a back wall is.
fn wall_is_a_sheet(node: &Planned) -> bool {
    let PlannedKind::Panel { size, thickness, .. } = &node.kind else { return false };
    let narrow = size.length().micrometres().min(size.width().micrometres());
    let thickness = thickness.micrometres();
    thickness > 0 && narrow > 0 && thickness.saturating_mul(WALL_SHEET) <= narrow
}

/// Whether the panel is a long narrow strip, the geometry a plinth or a cornice board has.
fn trim_is_a_strip(node: &Planned) -> bool {
    let PlannedKind::Panel { size, .. } = &node.kind else { return false };
    let first = size.length().micrometres();
    let second = size.width().micrometres();
    let (long, narrow) = if first >= second { (first, second) } else { (second, first) };
    narrow > 0 && long >= narrow.saturating_mul(TRIM_ASPECT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_standard_word_claims_its_role_and_a_shops_word_claims_nothing() {
        assert_eq!(claim("Стойка правая"), Claim::Upright);
        assert_eq!(claim("Полка жесткая"), Claim::Shelf);
        assert_eq!(claim("Дно ящика"), Claim::Shelf);
        assert_eq!(claim("Задняя стенка"), Claim::Wall);
        assert_eq!(claim("Цоколь"), Claim::Trim);
        assert_eq!(claim("Карниз"), Claim::Trim);
        assert_eq!(claim("Стол открытый угловой"), Claim::ProductWord);
        assert_eq!(claim("Полотно панели"), Claim::Never);
        assert_eq!(claim("Группа крепежа Саморез 4.0х16"), Claim::Group);
        assert_eq!(claim("Линия крепежа Конфирмат 6.4х50"), Claim::Line);
        assert_eq!(claim("Саморез 4,0х16"), Claim::Fastener);
        assert_eq!(claim("фсГл"), Claim::Other);
        assert_eq!(claim("Полотно фасада"), Claim::Other);
        assert_eq!(claim("Столешница"), Claim::Other);
        assert_eq!(claim("Иванов шкаф"), Claim::Other, "a word only at the end is not the product word at the head");
    }
}
