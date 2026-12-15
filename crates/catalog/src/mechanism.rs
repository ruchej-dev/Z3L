//! A mechanism: a classed record whose parts a hardware rule table names (O32).
//!
//! A hinge is not one record but a system — a cup, a mounting plate and a cap — chosen by the build's
//! own numbers (carcass thickness, door thickness, overlay, opening angle, mounting). The axes of the
//! rule table are those numbers; its result fields are the records and their counts, `<field>` a
//! record and `<field>-count` its count (absent means one). A mechanism with one record is the same
//! shape, so a pantograph needs no second path. The articulation stays out of it: the table answers
//! which parts, never how they move.

use std::collections::BTreeMap;

use model::ItemId;

use crate::catalogue::Catalogue;
use crate::error::CatalogError;
use crate::rule::{AxisValue, FieldType, RuleFamily, RuleValue};
use crate::slug::Slug;
use crate::view::LAYOUT_RULE_SLUG;

/// One part a mechanism resolves to: the rule field that named it, the record and its count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MechanismPart {
    /// The rule field that named this part.
    pub field: Slug,
    /// The record the field names.
    pub item: ItemId,
    /// How many of it one mechanism takes.
    pub count: u64,
}

impl Catalogue {
    /// Resolves `mechanism` into the parts its hardware rule table names for `inputs`.
    ///
    /// The record must carry a class (a mechanism is a class, never a bare record) and name a
    /// hardware rule table in its `layout-rule` row. A missing axis value or a value no row covers is
    /// the table's own refusal naming the axis and the value; a field naming a record the directory
    /// does not hold is a refusal naming both.
    pub fn mechanism_parts(
        &self,
        mechanism: ItemId,
        inputs: &BTreeMap<Slug, AxisValue>,
    ) -> Result<Vec<MechanismPart>, CatalogError> {
        let item = self
            .item(mechanism)
            .ok_or(CatalogError::MechanismNoClass { item: mechanism, name: mechanism.to_string() })?;
        if item.class().is_none() {
            return Err(CatalogError::MechanismNoClass { item: mechanism, name: item.name().to_owned() });
        }
        let name = item.name().to_owned();
        let Some(rule) = self.rule_name(item, LAYOUT_RULE_SLUG).map(str::to_owned) else {
            return Err(CatalogError::MechanismNoRule { item: mechanism, name });
        };
        let slug = Slug::new(rule.clone()).map_err(|_| CatalogError::MechanismUnknownRule {
            item: mechanism,
            name: name.clone(),
            rule: rule.clone(),
        })?;
        let table = self
            .rule_for(&slug, RuleFamily::Hardware, mechanism, None)
            .ok_or(CatalogError::MechanismUnknownRule { item: mechanism, name: name.clone(), rule })?;
        let cell = table.apply(inputs)?;
        let mut parts = Vec::new();
        for field in table.fields() {
            if field.ty() != FieldType::Item {
                continue;
            }
            let Some(RuleValue::Item(part)) = cell.value(field.key()) else {
                continue;
            };
            if self.item(*part).is_none() {
                return Err(CatalogError::MechanismUnknownPart {
                    item: mechanism,
                    field: field.key().to_string(),
                    part: *part,
                });
            }
            let count_key = Slug::new(format!("{}-count", field.key())).ok();
            let count = count_key
                .as_ref()
                .and_then(|key| cell.value(key))
                .and_then(|value| match value {
                    RuleValue::Count(count) => Some(*count),
                    _ => None,
                })
                .unwrap_or(1);
            parts.push(MechanismPart { field: field.key().clone(), item: *part, count });
        }
        if parts.is_empty() {
            return Err(CatalogError::MechanismNoParts { table: table.id().to_string() });
        }
        Ok(parts)
    }

    /// The hardware rule table a record names, when its class and its rule both resolve.
    pub fn mechanism_table(&self, mechanism: ItemId) -> Option<&crate::rule::RuleTable> {
        let item = self.item(mechanism)?;
        item.class()?;
        let rule = Slug::new(self.rule_name(item, LAYOUT_RULE_SLUG)?).ok()?;
        self.rule_for(&rule, RuleFamily::Hardware, mechanism, None)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::collections::BTreeMap;

    use model::ItemId;
    use units::Length;

    use super::*;
    use crate::catalogue::Registries;
    use crate::item::NomenclatureItem;
    use crate::kind::{Kind, KindCode, KindRegistry, Trait};
    use crate::money::{Currency, Money};
    use crate::price::Price;
    use crate::property::{Property, PropertyCode, PropertyRegistry, PropertyType, PropertyValue};
    use crate::rule::{
        AxisDomain, AxisKey, AxisType, AxisValue, FieldType, RuleAxis, RuleCell, RuleField, RuleOwner, RuleTable,
        RuleTableParts, RuleValue,
    };
    use crate::slug::Slug;

    fn slug(text: &str) -> Slug {
        Slug::new(text).expect("a slug")
    }

    fn id(serial: u32) -> ItemId {
        ItemId::new(712, serial).expect("an item id")
    }

    fn price(minor: u64) -> PropertyValue {
        PropertyValue::Money(Price::typed(Money::from_minor(minor), Currency::new("RUB", 100).expect("a currency")))
    }

    fn part(serial: u32, name: &str, minor: u64) -> NomenclatureItem {
        NomenclatureItem::new(
            id(serial),
            KindCode::new(1).expect("a kind"),
            name,
            slug(name),
            BTreeMap::from([(PropertyCode::new(1).expect("a code"), price(minor))]),
        )
        .expect("a part")
        .classed_as("50.02".parse().expect("a class"))
    }

    /// A three-part hinge system: cup, plate and cap, chosen by the four build numbers.
    fn hinge_fixture() -> Catalogue {
        let mechanism = NomenclatureItem::new(
            id(1),
            KindCode::new(1).expect("a kind"),
            "Cup hinge system",
            slug("cup-hinge-system"),
            BTreeMap::from([(PropertyCode::new(2).expect("a code"), PropertyValue::Rule("hinge-system".to_owned()))]),
        )
        .expect("the mechanism")
        .classed_as("50.02".parse().expect("a class"));
        let properties = PropertyRegistry::new([
            Property::new(PropertyCode::new(1).expect("a code"), slug("price"), "Price", PropertyType::Money)
                .expect("price"),
            Property::new(
                PropertyCode::new(2).expect("a code"),
                slug(LAYOUT_RULE_SLUG),
                "Layout rule",
                PropertyType::Rule { family: RuleFamily::Hardware },
            )
            .expect("layout rule"),
        ])
        .expect("two rows");
        let kind = Kind::new(
            KindCode::new(1).expect("a kind"),
            slug("hinge-part"),
            "Hinge part",
            [PropertyCode::new(1).expect("a code"), PropertyCode::new(2).expect("a code")],
            [],
            [Trait::Bought, Trait::PricePiece],
        )
        .expect("a kind");
        let directory = Catalogue::new(
            [mechanism, part(2, "cup", 30_000), part(3, "plate", 15_000), part(4, "cap", 500)],
            Registries { kinds: KindRegistry::new([kind]).expect("one kind"), properties, ..Registries::default() },
        )
        .expect("a directory");

        let thickness = slug("thickness");
        let overlay = slug("overlay");
        let angle = slug("angle");
        let mounting = slug("mounting");
        let axis_thickness = RuleAxis::of(
            thickness.clone(),
            AxisType::Length,
            AxisDomain::Steps { min: 15_000, max: 17_000, step: 1_000 },
        );
        let axis_overlay = RuleAxis::of(
            overlay.clone(),
            AxisType::Slug,
            AxisDomain::Values(vec![AxisValue::Slug(slug("inset")), AxisValue::Slug(slug("overlay"))]),
        );
        let axis_angle = RuleAxis::of(
            angle.clone(),
            AxisType::Number,
            AxisDomain::Values(vec![AxisValue::Number(95_000), AxisValue::Number(110_000), AxisValue::Number(165_000)]),
        );
        let axis_mounting =
            RuleAxis::of(mounting.clone(), AxisType::Slug, AxisDomain::Values(vec![AxisValue::Slug(slug("screw"))]));
        let cup = slug("cup");
        let cup_count = slug("cup-count");
        let plate = slug("plate");
        let plate_count = slug("plate-count");
        let cap = slug("cap");
        let cap_count = slug("cap-count");
        let mut cells = Vec::new();
        for thick in [15_000i64, 16_000, 17_000] {
            for overlay_value in ["inset", "overlay"] {
                for angle_value in [95_000i64, 110_000, 165_000] {
                    let special = thick == 16_000 && overlay_value == "overlay" && angle_value == 110_000;
                    cells.push(RuleCell::new(
                        [
                            AxisKey::point(AxisValue::Length(Length::from_micrometres(thick))),
                            AxisKey::point(AxisValue::Slug(slug(overlay_value))),
                            AxisKey::point(AxisValue::Number(angle_value)),
                            AxisKey::point(AxisValue::Slug(slug("screw"))),
                        ],
                        [
                            (cup.clone(), RuleValue::Item(id(2))),
                            (cup_count.clone(), RuleValue::Count(2)),
                            (plate.clone(), RuleValue::Item(id(3))),
                            (plate_count.clone(), RuleValue::Count(1)),
                            (cap.clone(), RuleValue::Item(id(4))),
                            (cap_count.clone(), RuleValue::Count(if special { 2 } else { 1 })),
                        ],
                    ));
                }
            }
        }
        let table = RuleTable::new(RuleTableParts {
            id: slug("hinge-system-table"),
            label: "Hinge system".to_owned(),
            family: RuleFamily::Hardware,
            rule: slug("hinge-system"),
            owner: RuleOwner::Item(id(1)),
            axes: vec![axis_thickness, axis_overlay, axis_angle, axis_mounting],
            fields: vec![
                RuleField::new(cup, FieldType::Item, true),
                RuleField::new(cup_count, FieldType::Count, false),
                RuleField::new(plate, FieldType::Item, true),
                RuleField::new(plate_count, FieldType::Count, false),
                RuleField::new(cap, FieldType::Item, true),
                RuleField::new(cap_count, FieldType::Count, false),
            ],
            cells,
        })
        .expect("a complete table");
        directory.with_rules([table]).expect("the rule answers")
    }

    fn inputs(thickness_mm: i64, overlay: &str, angle: i64) -> BTreeMap<Slug, AxisValue> {
        BTreeMap::from([
            (slug("thickness"), AxisValue::Length(Length::from_micrometres(thickness_mm * 1_000))),
            (slug("overlay"), AxisValue::Slug(slug(overlay))),
            (slug("angle"), AxisValue::Number(angle)),
            (slug("mounting"), AxisValue::Slug(slug("screw"))),
        ])
    }

    #[test]
    fn a_hinge_system_resolves_its_cup_plate_and_cap_from_its_rule() {
        let directory = hinge_fixture();
        let parts = directory.mechanism_parts(id(1), &inputs(16, "overlay", 110_000)).expect("the system resolves");
        assert_eq!(parts.len(), 3, "a cup, a plate and a cap");
        assert_eq!(parts[0].field.as_str(), "cup");
        assert_eq!(parts[0].item, id(2));
        assert_eq!(parts[0].count, 2);
        assert_eq!(parts[1].field.as_str(), "plate");
        assert_eq!(parts[1].item, id(3));
        assert_eq!(parts[2].field.as_str(), "cap");
        assert_eq!(parts[2].item, id(4));
        assert_eq!(parts[2].count, 2);
    }

    #[test]
    fn a_thickness_no_row_covers_is_refused_naming_the_thickness() {
        let directory = hinge_fixture();
        let refusal =
            directory.mechanism_parts(id(1), &inputs(25, "overlay", 110_000)).expect_err("25 mm is off the table");
        let sentence = refusal.to_string();
        assert!(sentence.contains("thickness"), "{sentence}");
        assert!(sentence.contains("25"), "{sentence}");
    }

    #[test]
    fn a_mechanism_record_with_no_class_is_refused_by_name() {
        let directory = hinge_fixture();
        let bare = NomenclatureItem::new(
            id(9),
            KindCode::new(1).expect("a kind"),
            "Bare hinge",
            slug("bare-hinge"),
            BTreeMap::from([(PropertyCode::new(2).expect("a code"), PropertyValue::Rule("hinge-system".to_owned()))]),
        )
        .expect("a bare record");
        let directory = {
            let mut registries = Registries {
                kinds: directory.kinds().clone(),
                properties: directory.properties().clone(),
                ..Registries::default()
            };
            registries.families = directory.families().clone();
            registries.systems = directory.systems().clone();
            registries.sets = directory.sets().clone();
            registries.units = directory.units().clone();
            registries.folders = directory.folders().clone();
            let mut items: Vec<NomenclatureItem> = directory.items().cloned().collect();
            items.push(bare);
            Catalogue::new(items, registries).expect("with the bare record")
        };
        let refusal = directory.mechanism_parts(id(9), &inputs(16, "overlay", 110_000)).expect_err("no class");
        let sentence = refusal.to_string();
        assert!(sentence.contains("Bare hinge") && sentence.contains("712-9"), "{sentence}");
        assert!(sentence.contains("no class") || sentence.contains("carries no class"), "{sentence}");
    }
}
