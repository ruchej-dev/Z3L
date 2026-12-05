//! K3-Mebel's classifier of furniture elements, and the class each code becomes here.
//!
//! K3 states what a furniture element *is* as six digits, written in the file's own `FurnType`
//! chunk and on every element the program exports: a *base* pair, a *type* pair inside that base and
//! a *form* pair. The base says which family of thing it is — a panel, a profile, a length of stock,
//! a bought fitting, the carcass of a product, a front, a drawer, a machining operation — the type
//! says which one of that family, and the form says what shape it has: straight, bent, overlay,
//! inset, and so on. `000000` is the classifier's own "not classified" and is the value every
//! unclassified element carries.
//!
//! **The form is not the class.** A bent shelf is a shelf and an inset door is a door, so a code is
//! looked up by its first four digits and the last two never change the answer; a class table keyed
//! by all six would need a row per shape and would disagree with itself the moment a shape is added.
//!
//! **A code this build does not answer is not guessed.** The registry carries the codes a workshop
//! needs today; a code outside it — an edge band, a machining operation, a profile, a niche — is
//! [`None`] here rather than a made-up class, and the caller counts it as a thing the file says and
//! this build does not name (§4.9). Every row of the table is proved against the registry by the
//! test below, so a code cannot be added that names no class.
//!
//! The classifier is K3's own description of its format, studied as prior art (ADR/`plan/notes/K9.md`
//! records the page); the class numbers on the right are ours, and they are the only thing this
//! module decides.

use model::ClassCode;

use crate::k3::container::{self, Value};
use crate::k3::element::decode_cp1251;

/// The classifier's value for an element it does not classify.
pub const UNCLASSIFIED: &str = "000000";

/// One furniture type a project states: a scheme and a form would not change its class.
///
/// The code is kept as the six digits the file writes, because a document's class is the one thing
/// this build derives from it and a diagnostic has to be able to quote what the file said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FurnType {
    code: String,
    class: Option<ClassCode>,
}

impl FurnType {
    /// The six digits the file states.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The class this build gives that code, or `None` when it has none for it.
    pub const fn class(&self) -> Option<ClassCode> {
        self.class
    }
}

/// The class a K3 furniture type becomes, or `None` when this build has no class for it.
///
/// The code is the six digits of a classifier value; the last two are the form and are ignored. A
/// value that is not six digits, or that names a base and type the table does not hold, has no
/// class: a diagnostic that says so is worth more than a class invented from the nearest neighbour.
pub fn class_of(code: &str) -> Option<ClassCode> {
    if !is_code(code) {
        return None;
    }
    if code == UNCLASSIFIED {
        return Some(ClassCode::UNCLASSIFIED);
    }
    let digits = code.as_bytes();
    let key = [
        digits.first().copied().unwrap_or(b'0'),
        digits.get(1).copied().unwrap_or(b'0'),
        digits.get(2).copied().unwrap_or(b'0'),
        digits.get(3).copied().unwrap_or(b'0'),
    ];
    let key = std::str::from_utf8(&key).ok()?;
    TABLE.iter().find(|(held, _)| *held == key).and_then(|(_, class)| ClassCode::from_code(*class))
}

/// Whether `code` is six decimal digits, which is the whole shape of a classifier value.
fn is_code(code: &str) -> bool {
    code.len() == 6 && code.bytes().all(|byte| byte.is_ascii_digit())
}

/// Reads the `FurnType` chunk of section six: every furniture type the project states.
///
/// The chunk is a dictionary and not an array: it holds each type the project uses once, in
/// ascending order, and no scene node, block or element of the list points into it. So this is what
/// the *project* says it holds, never what one node is; a caller that needs a node's class has to
/// tell which of these codes belong to it (`plan/notes/K9.md` measures why).
///
/// A chunk that is missing yields nothing: an old or a foreign file may carry no classifier at all,
/// and a project without one is a project whose parts are unclassified rather than a refusal.
pub(crate) fn read(scene: &[u8]) -> Vec<FurnType> {
    let chunks = container::chunks(scene);
    let Some(index) = chunks.iter().position(|chunk| chunk.name == "FurnType") else {
        return Vec::new();
    };
    let Some(payload) = container::payload(scene, &chunks, index) else {
        return Vec::new();
    };
    container::values(payload)
        .into_iter()
        .filter_map(|value| match value {
            Value::Text(bytes) => Some(decode_cp1251(bytes)),
            _ => None,
        })
        .filter(|code| is_code(code))
        .map(|code| FurnType { class: class_of(&code), code })
        .collect()
}

/// The class table: K3's base and type digits, and the class of ours each one names.
///
/// The left column is the first four digits of the classifier value (`base` and `type`); the right
/// is our registry's code. A pair that is absent has no class here, and the groups absent on purpose
/// are named in `docs/domain/k3-file.md`: the profiles, the edge band, the fastener parts, the
/// machining operations, the niches, the facades whose mounting form decides their class, and every
/// family our registry does not hold yet.
const TABLE: &[(&str, u32)] = &[
    // 01 — a panel. The blank itself has no role and therefore no class; a role does.
    ("0101", 101_100), // shelf — a horizontal panel
    ("0102", 101_000), // upright — a vertical panel
    ("0103", 101_200), // wall — the back panel of a carcass
    ("0104", 101_200), // face-mounted wall — the same part, fixed over the carcass
    ("0110", 200_100), // figured worktop — board cut to a shape, counted by area
    ("0111", 101_100), // shelf built from several pieces — still a shelf
    ("0112", 101_000), // the same, upright
    ("0113", 101_200), // the same, a wall
    ("0114", 101_200), // the same, face-mounted
    // 03 — a length of kitchen stock, bought or made as a run.
    ("0301", 200_100), // worktop
    ("0302", 200_300), // cornice
    ("0303", 200_400), // wall panel
    ("0305", 200_300), // a cornice made of profile
    ("0306", 200_200), // bottom profile — the plinth of a run
    ("0308", 200_200), // plinth
    // 04 — a bought fitting.
    ("0401", 500_400), // handle
    ("0403", 500_300), // runner
    ("0406", 500_200), // hinge, assembled or its cup — the same bought fitting
    ("0408", 500_700), // lifting mechanism
    ("0413", 500_800), // lock
    ("0414", 500_900), // furniture light
    ("0424", 501_000), // an accessory with no family of its own
    // 10..13 — a product and the carcass it is built around.
    ("1000", 700_100), // a product with no stated kind — the registry's placeholder
    ("1001", 100_100), // the body of a product — a cabinet
    ("1002", 100_100), // the same body, built from several parts
    ("1101", 100_100), // a chipboard body
    ("1201", 100_100), // a body of profile
    ("1301", 100_100), // a body of solid timber
    ("1013", 800_400), // sofa
    ("1023", 800_100), // chair
    ("1033", 800_100), // armchair — a chair with arms, and no class of its own
    // 10 — the appliances a kitchen project places. The rest of the family is not named here.
    ("1014", 600_100), // sink
    ("1024", 600_200), // hob
    ("1034", 600_400), // extractor
    ("1044", 600_600), // refrigerator
    ("1015", 600_500), // dishwasher
    ("1025", 600_700), // washing machine
    ("1055", 600_100), // a basin — the sink of a bathroom
    // 20..23 — a door system and the leaves it moves.
    ("2000", 501_100), // a sliding system
    ("2001", 501_100), // the same, bottom-running with a frame
    ("2002", 501_100), // the same, top-running without one
    ("2100", 102_200), // a sliding leaf
    ("2101", 102_200), // the leaf's partition
    ("2102", 102_200), // a suspended sliding leaf
    ("2301", 102_000), // a standard hinged door
    ("2302", 102_000), // a pivoting one
    ("2303", 102_000), // a carousel one
    ("2304", 102_000), // an angled one
    ("2305", 102_000), // an arched one
    // 30..31 — drawer systems and the boxes they carry.
    ("3000", 500_300), // an extension system — the runner the box rides on
    ("3101", 103_000), // a joiner's drawer, made in the shop
    ("3102", 103_100), // a bought metal box
    ("3103", 103_100), // a bought tapered box
    ("3104", 103_100), // a box on ball-bearing runners
    ("3105", 103_100), // a pull-out box
    ("3106", 103_100), // a box on concealed runners
    ("3107", 103_100), // a bought box of a named system
    ("3110", 103_100), // a box with a stated extension system
    // 40 — a railing system.
    ("4000", 200_600), // hanging rail
    // 50 — a facade. The solid one is the front this build names; the display, the combined and the
    // framed front are their own things and have no class yet.
    ("5001", 102_000), // a solid front
];

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    const CUBE: &[u8] = include_bytes!("../../tests/fixtures/k3/215.k3");
    const HINGE: &[u8] = include_bytes!("../../tests/fixtures/k3/Накладная.k3");
    const CABINET: &[u8] = include_bytes!("../../tests/fixtures/k3/214.k3");

    #[test]
    fn a_panel_reads_as_the_panel_its_type_names() {
        assert_eq!(class_of("010100"), ClassCode::from_code(101_100), "a shelf is a horizontal panel");
        assert_eq!(class_of("010200"), ClassCode::from_code(101_000), "an upright is a vertical one");
        assert_eq!(class_of("010300"), ClassCode::from_code(101_200), "a wall is the back panel");
        assert_eq!(class_of("010000"), None, "a blank panel states no role, so it states no class");
    }

    #[test]
    fn a_fitting_and_a_product_read_as_the_classes_the_registry_holds() {
        assert_eq!(class_of("040600"), ClassCode::from_code(500_200), "a hinge is the cup hinge");
        assert_eq!(class_of("040100"), ClassCode::from_code(500_400), "a handle is the handle");
        assert_eq!(class_of("110101"), ClassCode::from_code(100_100), "a chipboard body is a cabinet");
        assert_eq!(class_of("500101"), ClassCode::from_code(102_000), "a solid straight front is a door");
        assert_eq!(class_of("230100"), ClassCode::from_code(102_000), "a hinged door is the same front");
        assert_eq!(class_of("310100"), ClassCode::from_code(103_000), "a joiner's drawer is made");
        assert_eq!(class_of("310300"), ClassCode::from_code(103_100), "a bought box is bought");
    }

    #[test]
    fn the_form_never_changes_the_class() {
        for (straight, bent) in [("500100", "500102"), ("230100", "230500"), ("010100", "010102")] {
            assert_eq!(class_of(straight), class_of(bent), "{straight} and {bent} are the same kind of thing");
        }
        assert_eq!(class_of("110101"), class_of("110123"), "any form of a chipboard body is a body");
    }

    #[test]
    fn a_code_this_build_does_not_name_is_no_class_at_all() {
        assert_eq!(class_of("050000"), None, "an edge band is a panel's property, not a node");
        assert_eq!(class_of("800800"), None, "a run of fasteners is a machining, not a part");
        assert_eq!(class_of("020000"), None, "the registry holds no profile class");
        assert_eq!(class_of("111100"), None, "the registry holds no niche class");
        assert_eq!(class_of(UNCLASSIFIED), Some(ClassCode::UNCLASSIFIED), "the file's own unclassified");
        for wrong in ["", "11010", "1101011", "11010a", "-11010", " 11010"] {
            assert_eq!(class_of(wrong), None, "`{wrong}` is not a classifier value");
        }
    }

    #[test]
    fn every_mapped_code_names_a_class_the_registry_will_assign() {
        for (key, class) in TABLE {
            assert_eq!(key.len(), 4, "`{key}` is a base and a type");
            assert!(key.bytes().all(|byte| byte.is_ascii_digit()), "`{key}` is digits");
            let code = ClassCode::from_code(*class).unwrap_or_else(|| panic!("{class} is not a class code"));
            assert!(!code.is_unclassified(), "`{key}` maps to the unclassified class");
            assert!(code.is_assignable(), "`{key}` maps to {code:?}, which no node may carry");
        }
    }

    #[test]
    fn the_cabinet_states_eighteen_types_and_this_build_names_nine_of_them() {
        // The whole measurement, kept as one assertion so a change in the table is deliberate: the
        // cabinet's own `FurnType` chunk is a dictionary of the types it uses, and this build names
        // the panels, the fittings and the body — and says nothing about the rest.
        let project = crate::k3::read(CABINET).expect("the cabinet");
        let types = project.furn_types();
        assert_eq!(types.len(), 18, "the cabinet's own types");
        let unclassified: Vec<&str> = types.iter().filter(|kind| kind.class().is_none()).map(FurnType::code).collect();
        assert_eq!(
            unclassified,
            vec!["010000", "020000", "040000", "050000", "060000", "111101", "800400", "800500", "800800"],
            "the blank panel, the profile, the accessory family, the band, the fastener parts, the \
             niche and the three machining runs"
        );
        let known: Vec<&str> = types.iter().filter(|kind| kind.class().is_some()).map(FurnType::code).collect();
        assert_eq!(
            known,
            vec!["010100", "010200", "010300", "040100", "040600", "100000", "110101", "230100", "500101"]
        );
    }

    #[test]
    fn a_project_without_the_chunk_states_no_types() {
        let cube = crate::k3::read(CUBE).expect("the cube");
        assert!(cube.furn_types().is_empty(), "the cube carries no classifier");
        let hinge = crate::k3::read(HINGE).expect("the hinge");
        assert!(hinge.furn_types().is_empty(), "the hinge is a part, not a product with a type list");
    }
}

/// A board's position code: the number K3's macro interface takes as a panel's type, and the number
/// the same unit block carries at its own `+31`.
///
/// It is not the classifier's six-digit code, and it is not a free choice of the shop: the four
/// values are fixed by the programme's own constructor, and the classifier's code is derived from
/// one of them by [`PanelType::furn_type`]. A board whose block states another number is not a board
/// this build can class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelType {
    /// `11` — a post or a side: the panel that carries the vertical extent of what it stands in.
    Upright,
    /// `12` — a shelf, a bottom or a top: a panel spanning between uprights.
    Shelf,
    /// `13` — a face-mounted wall, fixed over the carcass rather than into it.
    OverlayWall,
    /// `14` — an inset wall, let into a groove.
    InsetWall,
}

impl PanelType {
    /// The position code the unit block states, or `None` when it states none of the four.
    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            11 => Some(Self::Upright),
            12 => Some(Self::Shelf),
            13 => Some(Self::OverlayWall),
            14 => Some(Self::InsetWall),
            _ => None,
        }
    }

    /// The code the file writes.
    pub const fn code(self) -> u32 {
        match self {
            Self::Upright => 11,
            Self::Shelf => 12,
            Self::OverlayWall => 13,
            Self::InsetWall => 14,
        }
    }

    /// The classifier's code for this position, as `FurnType` writes it.
    pub const fn furn_type(self) -> &'static str {
        match self {
            Self::Upright => "010200",
            Self::Shelf => "010100",
            Self::OverlayWall => "010400",
            Self::InsetWall => "010300",
        }
    }

    /// The class of ours this position becomes.
    pub fn class(self) -> Option<ClassCode> {
        class_of(self.furn_type())
    }
}

/// What a unit's own block states at `+25` about the kind of thing the unit is.
///
/// The kinds are the programme's internal ones and come from the block, not from a name; only a
/// board has a class this build can read (its position code, see [`PanelType`]), so the rest are
/// named here for the diagnostic that counts what an import leaves unclassified.
pub const fn unit_kind(code: u16) -> Option<&'static str> {
    match code {
        61 => Some("board"),
        65 => Some("rail"),
        66 => Some("profile"),
        68 => Some("hinge"),
        69..=71 => Some("fixing"),
        72 => Some("hanger"),
        _ => None,
    }
}

#[cfg(test)]
mod position_tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn a_boards_position_names_its_classifier_code_and_our_class() {
        // The four numbers the file writes at +31 of a board's unit block, each with the classifier
        // code it stands for and the registry row that code names.
        let expected = [
            (11_u32, "010200", 101_000_u32),
            (12, "010100", 101_100),
            (13, "010400", 101_200),
            (14, "010300", 101_200),
        ];
        for (code, furn, class) in expected {
            let panel = PanelType::from_code(code).unwrap_or_else(|| panic!("{code} is a position code"));
            assert_eq!(panel.code(), code, "the code round-trips");
            assert_eq!(panel.furn_type(), furn, "position {code} is classifier {furn}");
            assert_eq!(panel.class(), ClassCode::from_code(class), "position {code} is class {class}");
        }
        for other in [0_u32, 1, 2, 10, 15, 61] {
            assert_eq!(PanelType::from_code(other), None, "{other} is not a position code");
        }
    }

    #[test]
    fn the_measured_unit_kinds_are_named_and_others_are_not() {
        for (code, name) in [(61_u16, "board"), (65, "rail"), (66, "profile"), (68, "hinge"), (72, "hanger")] {
            assert_eq!(unit_kind(code), Some(name), "kind {code}");
        }
        assert_eq!(unit_kind(69), Some("fixing"));
        assert_eq!(unit_kind(71), Some("fixing"));
        for other in [0_u16, 1, 60, 64, 67, 73, 100] {
            assert_eq!(unit_kind(other), None, "{other} is not a kind this build names");
        }
    }
}

/// One prototype recipe the project states: the type code it builds and the box it declares.
///
/// `ProtoParams` keys a recipe by the classifier's code and states the object's own lengths under
/// names of its own (`w`/`d`/`h` for a carcass or a niche, `W`/`H` for a front, `S`/`Hd` for a door,
/// and other keys for the rest). So a recipe is a *box* only when it states all three sides, and a
/// group whose own box is those three numbers, in any axis order, is an object of that type — the
/// only way this file says what a prototype-created object is (`docs/domain/k3-file.md`).
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    code: String,
    class: Option<ClassCode>,
    box_: Option<[f64; 3]>,
}

impl Recipe {
    /// The classifier's code this recipe builds.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The class that code names, or `None` when this build has none for it.
    pub const fn class(&self) -> Option<ClassCode> {
        self.class
    }

    /// The three sides the recipe declares, or `None` when it does not declare all three.
    pub const fn box_sides(&self) -> Option<[f64; 3]> {
        self.box_
    }

    /// Whether a group's own three sides are this recipe's, in any axis order, to a micrometre.
    pub fn matches(&self, sides: [f64; 3]) -> bool {
        let Some(want) = self.box_ else { return false };
        let mut want = want;
        let mut got = sides;
        want.sort_by(f64::total_cmp);
        got.sort_by(f64::total_cmp);
        want.iter().zip(got).all(|(left, right)| (left - right).abs() <= BOX_TOLERANCE)
    }
}

/// How far a group's side may be from a recipe's and still be that recipe's object, in millimetres.
const BOX_TOLERANCE: f64 = 0.001;

/// Reads the prototype recipes of section six, one per `ProtoParams` record.
///
/// A record is a marker, the classifier's code and then `key=value` strings. A record whose code is
/// not six digits, or whose lengths are not numbers, is skipped: the recipes are a semantic layer and
/// never the geometry, so a fault in one yields no recipe and not a refusal.
pub(crate) fn recipes(scene: &[u8]) -> Vec<Recipe> {
    let chunks = container::chunks(scene);
    let Some(index) = chunks.iter().position(|chunk| chunk.name == "ProtoParams") else {
        return Vec::new();
    };
    let Some(payload) = container::payload(scene, &chunks, index) else {
        return Vec::new();
    };
    container::records(payload)
        .into_iter()
        .filter_map(|(kind, record)| match kind {
            1 => Some(decode_cp1251(record)),
            _ => None,
        })
        .filter_map(|body| {
            let mut fields = body.split('\u{0}').filter(|field| !field.is_empty() && !field.starts_with('\u{1}'));
            let code = fields.next()?.to_owned();
            if !is_code(&code) {
                return None;
            }
            let mut sides: [Option<f64>; 3] = [None; 3];
            for field in fields {
                let Some((key, value)) = field.split_once('=') else { continue };
                let Some(slot) = side_slot(key) else { continue };
                let Ok(number) = value.trim().parse::<f64>() else { continue };
                if number.is_finite()
                    && number > 0.0
                    && let Some(cell) = sides.get_mut(slot)
                {
                    *cell = Some(number);
                }
            }
            let box_ = match sides {
                [Some(w), Some(d), Some(h)] => Some([w, d, h]),
                _ => None,
            };
            Some(Recipe { class: class_of(&code), code, box_ })
        })
        .collect()
}

/// Which of a recipe's three sides a parameter name states, for the two spellings the samples use.
///
/// The names are the programme's own: a carcass and a niche state `w`, `d` and `h`, a front states
/// `W` and `H`, and a door states `S` and `Hd` — which is why a door never matches a box here: it
/// states two sides and the third is its thickness.
fn side_slot(key: &str) -> Option<usize> {
    match key.trim().to_ascii_lowercase().as_str() {
        "w" => Some(0),
        "d" => Some(1),
        "h" | "hd" => Some(2),
        _ => None,
    }
}

#[cfg(test)]
mod recipe_tests {
    #![allow(clippy::expect_used)]

    use super::*;

    const CABINET: &[u8] = include_bytes!("../../tests/fixtures/k3/214.k3");

    #[test]
    fn a_recipe_states_its_type_and_its_box() {
        let project = crate::k3::read(CABINET).expect("the cabinet");
        let recipes = project.recipes();
        assert_eq!(recipes.len(), 4, "the cabinet states four recipes");
        let carcass = recipes.iter().find(|recipe| recipe.code() == "110101").expect("the carcass recipe");
        assert_eq!(carcass.box_sides(), Some([300.0, 298.0, 720.0]), "the carcass's own box");
        assert_eq!(carcass.class(), ClassCode::from_code(100_100), "a chipboard carcass is a cabinet");
        assert!(carcass.matches([298.0, 720.0, 300.0]), "the box matches in any axis order");
        assert!(!carcass.matches([300.0, 298.0, 721.0]), "a millimetre out is another object");
        let door = recipes.iter().find(|recipe| recipe.code() == "230100").expect("the door recipe");
        assert_eq!(door.box_sides(), None, "a door states two sides, so it states no box");
        assert!(door.class().is_some(), "but its class is still the classifier's");
    }
}
