//! The selected instance card: the lines its model drills with, and the switch that gates them.
//!
//! An instance places a catalogue record and owns nothing the record owns, so the card does not
//! edit the model: it shows the drilling lines the model carries — each line's bores, at the
//! diameters the model states — and one switch, which is the placement's own decision (O39). Off,
//! the lines are still listed and the card says they drill nothing, because the line is in the
//! model and only this placement stopped using it; the switch writes one `instance.drill.set` and
//! so is one undo entry.
//!
//! Changes when: the instance gains a field a person edits, or the resolve states the card should
//! name (O13).

use egui::{RichText, Ui};
use engine::{INSTANCE_DRILL_SET_ID, InstanceDrillSet, InstanceState, Session};
use model::{Bore, BoreDepth, Id, ItemId};
use text::{Lang, Message};

use crate::command::{dispatch, json};
use crate::section::section;
use crate::theme;

/// Persistent state of the instance card: the sentence of the last refused edit.
#[derive(Debug, Default)]
pub(crate) struct InstanceCard {
    error: Option<String>,
}

/// One line of a model, as the card lists it: its name and the bores it states.
struct Line {
    name: String,
    near: Option<Bore>,
    far: Option<Bore>,
}

impl InstanceCard {
    /// Draws the instance's card and dispatches its switch.
    pub(crate) fn show(&mut self, ui: &mut Ui, session: &mut Session, node: Id) {
        let lang = crate::language(ui.ctx());
        let Some((item, drill)) = session.project().instance(node).map(|instance| (instance.item(), instance.drill()))
        else {
            self.error = None;
            return;
        };
        // The resolve is derived data the card reads: ask for the current answer so a directory
        // that moved or a node that arrived a frame ago is named truthfully.
        session.resolve_instances();
        let state = session.instances().state(node).cloned();
        let resolved = matches!(state, Some(InstanceState::Resolved { .. }));
        let record = record_name(session, item);

        ui.separator();
        if let Some(sentence) = state.and_then(|state| model_note(&state, &record, lang)) {
            ui.add(egui::Label::new(RichText::new(sentence).color(theme::warn(ui))).wrap());
        }
        if resolved {
            // The model's lines are the part document's, read in its own frame: the card names what
            // the model carries, whether or not this placement drills with it.
            let lines = self.lines(session, node);
            section(ui, "instance.lines", Message::SectionModelLines.text(lang), false, |ui| {
                if lines.is_empty() {
                    ui.label(RichText::new(Message::InstanceNoLine.text(lang)).small().color(theme::text_dim(ui)));
                    return;
                }
                for line in &lines {
                    for bore in [line.near, line.far].into_iter().flatten() {
                        ui.label(bore_text(&line.name, bore, lang));
                    }
                }
            });

            let mut switched = drill;
            if ui.checkbox(&mut switched, Message::InstanceDrillOn.text(lang)).changed() && switched != drill {
                self.set_drill(session, node, switched);
            }
            if !drill {
                ui.label(RichText::new(Message::InstanceDrillOff.text(lang)).small().color(theme::text_dim(ui)));
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(theme::danger(ui), error);
        }
    }

    /// The lines the instance's model carries, with the names it gave them.
    fn lines(&self, session: &Session, node: Id) -> Vec<Line> {
        let Some(document) = session.instances().document(node) else {
            return Vec::new();
        };
        document
            .drillings()
            .into_iter()
            .filter_map(|at| {
                let name = document.drilling(at.id())?.name().to_owned();
                Some(Line { name, near: at.near(), far: at.far() })
            })
            .collect()
    }

    /// Switches the model's lines for this placement; one command, one undo entry.
    fn set_drill(&mut self, session: &mut Session, node: Id, drill: bool) {
        let params = InstanceDrillSet { node, drill };
        match json(&params).and_then(|params| dispatch(session, INSTANCE_DRILL_SET_ID, &params)) {
            Ok(_) => self.error = None,
            Err(error) => self.error = Some(error),
        }
    }
}

/// The name the card prints for the record an instance places, in the person's language.
fn record_name(session: &Session, item: ItemId) -> String {
    session
        .catalogue()
        .item(item)
        .map(|record| record.name().to_owned())
        .or_else(|| session.interior().asset(item).map(|asset| asset.name().to_owned()))
        .unwrap_or_else(|| item.to_string())
}

/// Why an unresolved instance draws no model, naming the record and the reason.
///
/// A resolved instance says nothing here: its model is the card's lines and the viewport's body.
fn model_note(state: &InstanceState, record: &str, lang: Lang) -> Option<String> {
    match state {
        InstanceState::Resolved { .. } => None,
        InstanceState::MissingItem { .. } => Some(Message::InstanceModelMissingRecord.with(lang, [record])),
        InstanceState::NoPart { .. } => Some(Message::InstanceModelNoPart.with(lang, [record])),
        InstanceState::MissingPart { path, .. } => {
            Some(Message::InstanceModelMissingPart.with(lang, [record, path.as_str()]))
        }
        InstanceState::PartChanged { .. } => Some(Message::InstanceModelChanged.with(lang, [record])),
        InstanceState::Refused { message, .. } => {
            Some(Message::InstanceModelRefused.with(lang, [record, message.as_str()]))
        }
        InstanceState::Cycle { .. } => Some(Message::InstanceModelCycle.with(lang, [record])),
        InstanceState::TooDeep { .. } => Some(Message::InstanceModelTooDeep.with(lang, [record])),
        InstanceState::Budget { .. } => Some(Message::InstanceModelBudget.with(lang, [record])),
    }
}

/// The sentence for one bore of a model's line, in the person's language.
fn bore_text(name: &str, bore: Bore, lang: Lang) -> String {
    let diameter = format!("{:.0}", bore.diameter().millimetres_f64());
    match bore.depth() {
        BoreDepth::Through => Message::InstanceLineThrough.with(lang, [name, diameter.as_str()]),
        BoreDepth::Blind(depth) => {
            let depth = format!("{:.0}", depth.millimetres_f64());
            Message::InstanceLineBlind.with(lang, [name, diameter.as_str(), depth.as_str()])
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::sync::Arc;

    use catalog::{
        Catalogue, ContentHash, Kind, KindCode, KindRegistry, NomenclatureItem, PartPath, PartRef, Registries, Slug,
    };
    use engine::{PartRead, PartSource};
    use geom::{DQuat, DVec3};
    use model::{Container, DrillingSegment, DrillingSpec, ItemId, Placement, Project};
    use testkit::millimetres;

    use super::*;

    /// A reader over one part document, keyed by the record that carries it.
    #[derive(Debug)]
    struct PartMap {
        item: ItemId,
        document: Box<Project>,
        hash: ContentHash,
    }

    impl PartSource for PartMap {
        fn read(&self, item: ItemId, _part: &PartRef) -> PartRead {
            if item == self.item {
                PartRead::Document { document: self.document.clone(), hash: self.hash.clone() }
            } else {
                PartRead::Missing
            }
        }
    }

    /// A session placing one hinge whose model holds one line of drilling.
    fn hinged() -> (Session, Id) {
        let item = ItemId::new(2, 7).expect("an item");
        let hash = ContentHash::of_bytes(b"hinge");
        let record = NomenclatureItem::new(
            item,
            KindCode::new(1).expect("a kind code"),
            "Hinge 35",
            Slug::new("hinge-35").expect("a slug"),
            Default::default(),
        )
        .expect("a record")
        .with_part(PartRef::new(PartPath::new("parts/hinge.z3l").expect("a path"), hash.clone(), None));
        let kinds = KindRegistry::new([Kind::new(
            KindCode::new(1).expect("a kind code"),
            Slug::new("hinge").expect("a slug"),
            "Hinge",
            [],
            [],
            [],
        )
        .expect("a kind")])
        .expect("one kind");
        let catalogue = Catalogue::new([record], Registries { kinds, ..Registries::default() }).expect("a directory");
        let turn = DQuat::from_rotation_x(std::f64::consts::PI);
        let spec = DrillingSpec::new(Some(Bore::through(millimetres(7)).expect("a bore")), None, millimetres(30), true)
            .expect("a line spec");
        let segment = DrillingSegment::new(
            Id::new(3).expect("id"),
            "Cup",
            Placement::new(DVec3::new(10.0, 20.0, 30.0), turn).expect("a line"),
            spec,
        )
        .expect("a line");
        let part =
            Project::new(Container::new(Id::new(1).expect("id"), "Part", Placement::IDENTITY, vec![segment.into()]))
                .expect("a part document");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let at = Placement::new(DVec3::new(100.0, 100.0, 50.0), DQuat::IDENTITY).expect("a place");
        let instance = project.add_instance(root, "Hinge", item, at, None).expect("a hinge");
        let source = Arc::new(PartMap { item, document: Box::new(part), hash });
        let mut session = Session::with_directory(project, catalogue).with_parts(source);
        session.resolve_instances();
        (session, instance)
    }

    /// The directory of the card tests: one record of one kind.
    fn catalogue(record: NomenclatureItem) -> Catalogue {
        let kinds = KindRegistry::new([Kind::new(
            KindCode::new(1).expect("a kind code"),
            Slug::new("hinge").expect("a slug"),
            "Hinge",
            [],
            [],
            [],
        )
        .expect("a kind")])
        .expect("one kind");
        Catalogue::new([record], Registries { kinds, ..Registries::default() }).expect("a directory")
    }

    /// A session placing one record whose model answer the test controls.
    fn placing(record: NomenclatureItem, read: Option<PartRead>, hash: ContentHash) -> (Session, Id) {
        let item = record.id();
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let instance = project.add_instance(root, record.name(), item, Placement::IDENTITY, None).expect("an instance");
        let catalogue = catalogue(record);
        let source: Arc<dyn PartSource> = Arc::new(OptionalPart { item, read, hash });
        let mut session = Session::with_directory(project, catalogue).with_parts(source);
        session.resolve_instances();
        (session, instance)
    }

    /// A reader answering one chosen answer for one record.
    #[derive(Debug)]
    struct OptionalPart {
        item: ItemId,
        read: Option<PartRead>,
        hash: ContentHash,
    }

    impl PartSource for OptionalPart {
        fn read(&self, item: ItemId, _part: &PartRef) -> PartRead {
            if item != self.item {
                return PartRead::Missing;
            }
            match &self.read {
                Some(PartRead::Document { document, .. }) => {
                    PartRead::Document { document: document.clone(), hash: self.hash.clone() }
                }
                Some(read) => read.clone(),
                None => PartRead::Missing,
            }
        }
    }

    /// Every text one card painted with its section open.
    ///
    /// The card's one section starts folded (U143), so the helper presses its disclosure header
    /// before the lines inside it are read.
    fn painted(card: &mut InstanceCard, session: &mut Session, node: Id) -> Vec<String> {
        painted_in(card, session, node, Lang::En)
    }

    /// The same with an explicit interface language.
    fn painted_in(card: &mut InstanceCard, session: &mut Session, node: Id, lang: Lang) -> Vec<String> {
        let context = egui::Context::default();
        crate::set_language(&context, lang);
        let output = crate::section::opening::card(
            &context,
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 1200.0)),
            |ui| card.show(ui, session, node),
        );
        let mut texts = Vec::new();
        fn walk(shape: &egui::Shape, texts: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => texts.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, texts);
                    }
                }
                _ => {}
            }
        }
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts);
        }
        texts
    }

    #[test]
    fn the_card_lists_the_models_line_and_its_switch() {
        let (mut session, instance) = hinged();
        let mut card = InstanceCard::default();
        let texts = painted(&mut card, &mut session, instance);
        assert!(texts.iter().any(|text| text == "Model lines"), "the section names the model's lines: {texts:?}");
        assert!(texts.iter().any(|text| text.contains("Cup")), "and lists the line: {texts:?}");
        assert!(texts.iter().any(|text| text.contains("Ø7 mm")), "with the model's diameter: {texts:?}");
        assert!(texts.iter().any(|text| text == "Drill with the model's line"), "and its switch: {texts:?}");
        assert!(!texts.iter().any(|text| text.contains("switched off")), "which starts on");
        assert!(!texts.iter().any(|text| text.contains("not available")), "a resolved model says nothing is missing");
    }

    #[test]
    fn an_instance_with_no_model_file_names_the_record_and_why_nothing_is_drawn() {
        let item = ItemId::new(2, 8).expect("an item");
        let record = NomenclatureItem::new(
            item,
            KindCode::new(1).expect("a kind code"),
            "Dowel 8 x 30",
            Slug::new("dowel-8x30").expect("a slug"),
            Default::default(),
        )
        .expect("a record");
        let hash = ContentHash::of_bytes(b"none");
        let (mut session, instance) = placing(record, None, hash);
        let mut card = InstanceCard::default();
        let english = painted_in(&mut card, &mut session, instance, Lang::En);
        assert!(
            english.iter().any(|text| text.contains("Dowel 8 x 30")
                && text.contains("no model file")
                && text.contains("no model is drawn")),
            "the English card names the record and the reason: {english:?}"
        );
        let russian = painted_in(&mut card, &mut session, instance, Lang::Ru);
        assert!(
            russian.iter().any(|text| text.contains("Dowel 8 x 30")
                && text.contains("нет файла модели")
                && text.contains("модель не показана")),
            "the Russian card names the record and the reason: {russian:?}"
        );
    }

    #[test]
    fn an_instance_whose_model_file_is_missing_names_the_record_and_the_path() {
        let item = ItemId::new(2, 9).expect("an item");
        let hash = ContentHash::of_bytes(b"lost");
        let record = NomenclatureItem::new(
            item,
            KindCode::new(1).expect("a kind code"),
            "Confirmat 7 x 50",
            Slug::new("confirmat-7x50").expect("a slug"),
            Default::default(),
        )
        .expect("a record")
        .with_part(PartRef::new(
            PartPath::new("parts/confirmat-7x50.z3l").expect("a path"),
            hash.clone(),
            None,
        ));
        let (mut session, instance) = placing(record, Some(PartRead::Missing), hash);
        let mut card = InstanceCard::default();
        let english = painted_in(&mut card, &mut session, instance, Lang::En);
        assert!(
            english.iter().any(|text| text.contains("Confirmat 7 x 50")
                && text.contains("parts/confirmat-7x50.z3l")
                && text.contains("is missing")),
            "the English card names the record, the file and the reason: {english:?}"
        );
        let russian = painted_in(&mut card, &mut session, instance, Lang::Ru);
        assert!(
            russian.iter().any(|text| text.contains("Confirmat 7 x 50")
                && text.contains("parts/confirmat-7x50.z3l")
                && text.contains("не найден")),
            "the Russian card names the record, the file and the reason: {russian:?}"
        );
    }

    #[test]
    fn the_switch_is_one_entry_and_off_says_the_line_is_still_there() {
        let (mut session, instance) = hinged();
        let mut card = InstanceCard::default();
        let revision = session.project().revision();
        card.set_drill(&mut session, instance, false);
        assert!(card.error.is_none(), "the switch lands: {:?}", card.error);
        assert_eq!(session.project().revision(), revision.checked_next().expect("revision"), "one undo entry");
        assert!(!session.project().instance(instance).expect("the instance").drill());
        session.resolve_instances();

        let texts = painted(&mut card, &mut session, instance);
        assert!(texts.iter().any(|text| text.contains("Cup")), "the line is still listed: {texts:?}");
        assert!(
            texts.iter().any(|text| text.contains("switched off")),
            "and the card says it drills nothing: {texts:?}"
        );

        session.undo().expect("one undo switches it back");
        assert!(session.project().instance(instance).expect("the instance").drill());
    }
}
