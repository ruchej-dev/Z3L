//! The one inspector header every card shares (U186).
//!
//! The first row above the name field names what is selected: a kind glyph, the kind word and the
//! node's own name. When the kind's readable identity differs from that name — a panel's thickness
//! and material, a group's children, an object's geometry — it stands on the line below, truncated
//! to the panel's one column and readable whole on hover. A group offers the one action that enters
//! its contents; that is view state, so the header writes no document revision.
//!
//! Changes when: a node kind is added or a kind's identity gains a fact the header should name.

use egui::{Layout, RichText, Sense, Ui, Vec2};
use engine::Session;
use model::{CameraProjection, Id, LightKind, Project};
use text::{Lang, Message};

use crate::icons::{self, Icon};
use crate::theme;

/// The glyph's point size in the header row, one inline icon.
const GLYPH: f32 = 16.0;

/// How many child names a group's summary lists before it shortens to an ellipsis.
const CHILD_NAMES: usize = 3;

/// The kind a node is and the glyph that says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Group,
    Component,
    Array,
    Panel,
    Object,
    Camera,
    Light,
    Instance,
    Drilling,
}

impl Kind {
    fn of(project: &Project, id: Id) -> Option<Self> {
        if project.panel(id).is_some() {
            Some(Self::Panel)
        } else if id == project.root().id() {
            Some(Self::Group)
        } else if project.is_array(id) {
            Some(Self::Array)
        } else if project.is_container(id) {
            Some(if project.is_component(id) { Self::Component } else { Self::Group })
        } else if project.object(id).is_some() {
            Some(Self::Object)
        } else if project.camera(id).is_some() {
            Some(Self::Camera)
        } else if project.light(id).is_some() {
            Some(Self::Light)
        } else if project.instance(id).is_some() {
            Some(Self::Instance)
        } else if project.drilling(id).is_some() {
            Some(Self::Drilling)
        } else {
            None
        }
    }

    const fn word(self) -> Message {
        match self {
            Self::Group => Message::ContainerRoleGroup,
            Self::Component => Message::ContainerRoleComponent,
            Self::Array => Message::TreeFilterArray,
            Self::Panel => Message::TreeFilterPanel,
            Self::Object => Message::TreeFilterObject,
            Self::Camera => Message::TreeFilterCamera,
            Self::Light => Message::TreeFilterLight,
            Self::Instance => Message::TreeFilterInstance,
            Self::Drilling => Message::TreeFilterDrilling,
        }
    }

    const fn glyph(self) -> Icon {
        match self {
            Self::Group => icons::scene::GROUP,
            Self::Component => icons::scene::ASSEMBLY,
            Self::Array => icons::bodies::ARRAY,
            Self::Panel => icons::scene::PANEL,
            Self::Object => icons::scene::OBJECT,
            Self::Camera => icons::scene::CAMERA,
            Self::Light => icons::scene::LIGHT,
            Self::Instance => icons::scene::INSTANCE,
            Self::Drilling => icons::scene::DRILL,
        }
    }
}

/// What the header prints for one selected node, before any widget is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    /// The kind word the first row carries.
    pub(crate) word: Message,
    /// The kind glyph the first row paints.
    pub(crate) glyph: Icon,
    /// The node's own name, which may be an imported source name.
    pub(crate) name: String,
    /// The readable identity beside the name, or `None` when the name already says it.
    pub(crate) identity: Option<String>,
    /// Whether the header offers the one action that enters a container.
    pub(crate) enter: bool,
}

/// Describes the header of `id`, or `None` when the node is not in the document.
pub(crate) fn describe(session: &Session, id: Id, lang: Lang) -> Option<Header> {
    let project = session.project();
    let kind = Kind::of(project, id)?;
    let name = project.node(id)?.name().to_owned();
    let word = kind.word();
    let identity = identity(session, id, kind, lang);
    let enter = project.is_container(id) && id != project.root().id();
    let identity = identity.filter(|text| !text.trim().is_empty() && text != &name && text != word.text(lang));
    Some(Header { word, glyph: kind.glyph(), name, identity, enter })
}

/// The readable identity of the node: what the kind and its data say it is.
fn identity(session: &Session, id: Id, kind: Kind, lang: Lang) -> Option<String> {
    let project = session.project();
    match kind {
        Kind::Panel => {
            let panel = project.panel(id)?;
            let thickness = session
                .panel_geometry(id)
                .map_or_else(|_| panel.last_known_thickness(), |geometry| geometry.thickness());
            let material = match panel.material() {
                Some(item) => session
                    .catalogue()
                    .board(item)
                    .map(|board| board.name.clone())
                    .unwrap_or_else(|| Message::MissingMaterial.with(lang, [item])),
                None => panel
                    .material_name()
                    .map(str::to_owned)
                    .unwrap_or_else(|| Message::NoMaterial.text(lang).to_owned()),
            };
            Some(Message::InspectorPanelIdentity.with(lang, [thickness.millimetres_text(), material]))
        }
        Kind::Group | Kind::Component => {
            let container = project.container(id)?;
            let children = container.children();
            if children.is_empty() {
                return Some(Message::InspectorNoChildren.text(lang).to_owned());
            }
            let count = Message::counted(
                children.len(),
                Message::InspectorChildrenOne,
                Message::InspectorChildrenFew,
                Message::InspectorChildrenMany,
            )
            .text(lang);
            let mut names: Vec<&str> = children.iter().take(CHILD_NAMES).map(model::Node::name).collect();
            let mut list = names.join(", ");
            if children.len() > names.len() {
                list.push_str(", …");
            }
            names.clear();
            Some(Message::InspectorChildrenList.with(lang, [count, list]))
        }
        Kind::Array => Some(Message::TreeFilterArray.text(lang).to_owned()),
        Kind::Object => Some(model::naming::of_node(project, id)),
        Kind::Camera => {
            let camera = project.camera(id)?;
            Some(match camera.projection() {
                CameraProjection::Perspective { fov_y } => {
                    Message::InspectorCameraPerspective.with(lang, [format!("{:.0}", fov_y.degrees_f64())])
                }
                CameraProjection::Orthographic { height } => {
                    Message::InspectorCameraOrthographic.with(lang, [height.millimetres_text()])
                }
            })
        }
        Kind::Light => {
            let light = project.light(id)?;
            let word = match light.kind() {
                LightKind::Sun => Message::Sun,
                LightKind::Point => Message::Point,
                LightKind::Area => Message::Area,
                LightKind::Spot => Message::Spot,
            };
            Some(word.text(lang).to_owned())
        }
        Kind::Instance => {
            let instance = project.instance(id)?;
            Some(match session.catalogue().item(instance.item()) {
                Some(item) => item.name().to_owned(),
                None => Message::InspectorItemMissing.with(lang, [instance.item()]),
            })
        }
        Kind::Drilling => {
            let segment = project.drilling(id)?;
            let diameters: Vec<String> = [segment.near(), segment.far()]
                .into_iter()
                .flatten()
                .map(|bore| bore.diameter().millimetres_text())
                .collect();
            if diameters.is_empty() {
                None
            } else {
                Some(Message::InspectorDrillingIdentity.with(lang, [diameters.join(" / ")]))
            }
        }
    }
}

/// Draws the header for `id` and answers the group the enter button asked to open.
///
/// The header is the card's first row, above the name field, and stays one column wide: every line
/// truncates inside the panel and carries its whole text as the hover hint.
pub(crate) fn show(ui: &mut Ui, session: &Session, id: Id) -> Option<Id> {
    let lang = crate::language(ui.ctx());
    let header = describe(session, id, lang)?;
    let mut entered = None;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(GLYPH), Sense::hover());
        icons::paint_icon(ui, header.glyph, rect, GLYPH, theme::text_dim(ui));
        let word = header.word.text(lang);
        ui.add(egui::Label::new(RichText::new(word).strong()));
        if header.name != word && !header.name.trim().is_empty() {
            let name = header.name.clone();
            ui.add(egui::Label::new(RichText::new(format!("· {name}")).color(theme::text_dim(ui))).truncate())
                .on_hover_text(name);
        }
    });
    if let Some(identity) = header.identity {
        ui.horizontal(|ui| {
            if header.enter {
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(Message::InspectorEnterGroup.text(lang)).clicked() {
                        entered = Some(id);
                    }
                    ui.with_layout(Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(identity.clone()).color(theme::text_dim(ui))).truncate())
                            .on_hover_text(identity);
                    });
                });
            } else {
                ui.add(egui::Label::new(RichText::new(identity.clone()).color(theme::text_dim(ui))).truncate())
                    .on_hover_text(identity);
            }
        });
    }
    entered
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
    use engine::Session;
    use model::{Bore, Container, DrillingSpec, Geometry, LightSpec, Panel, PanelNominalSize, Placement};
    use testkit::{millimetres, sample_catalog, sample_material_id, sample_project};

    use super::*;

    fn ctx() -> egui::Context {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, Lang::En);
        ctx.enable_accesskit();
        ctx
    }

    fn session_with_every_kind() -> (Session, Vec<(Kind, Id)>) {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("panel id");
        let group = Id::new(3).expect("component id");
        let object = project
            .add_object(root, "Block", Placement::IDENTITY, Geometry::mesh(testkit::cube_mesh(millimetres(100))))
            .expect("an object");
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("a camera");
        let light =
            project.add_light(root, "Lamp", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("a light");
        let instance =
            project.add_instance(root, "Hinge", sample_material_id(), Placement::IDENTITY, None).expect("an instance");
        let drilling = project
            .add_drilling(
                root,
                "Line",
                Placement::IDENTITY,
                DrillingSpec::new(
                    Some(Bore::through(millimetres(8)).expect("near")),
                    Some(Bore::through(millimetres(5)).expect("far")),
                    millimetres(30),
                    true,
                )
                .expect("a drilling"),
            )
            .expect("a drilling node");
        let session = Session::with_directory(project, sample_catalog());
        (
            session,
            vec![
                (Kind::Panel, panel),
                (Kind::Component, group),
                (Kind::Object, object),
                (Kind::Camera, camera),
                (Kind::Light, light),
                (Kind::Instance, instance),
                (Kind::Drilling, drilling),
            ],
        )
    }

    #[test]
    fn every_node_kind_names_its_kind_word_and_glyph() {
        let (session, kinds) = session_with_every_kind();
        for (kind, id) in kinds {
            let header = describe(&session, id, Lang::En).expect("a header");
            assert_eq!(header.word, kind.word(), "{kind:?} has its kind word");
            assert_eq!(header.glyph, kind.glyph(), "{kind:?} has its glyph");
            assert!(header.glyph.is_drawn(), "{kind:?} glyph is a drawn asset");
            assert!(!header.name.is_empty(), "{kind:?} carries its name");
        }
    }

    #[test]
    fn a_named_group_says_group_with_its_child_count_and_enters() {
        let shelf = Panel::new(
            Id::new(3).expect("child"),
            "Shelf",
            PanelNominalSize::new(millimetres(600), millimetres(400)).expect("size"),
            None,
            millimetres(18),
            Placement::IDENTITY,
        )
        .expect("panel");
        let group = Container::new(Id::new(2).expect("group"), "81_1", Placement::IDENTITY, vec![shelf.into()]);
        let root = Container::new(Id::new(1).expect("root"), "Root", Placement::IDENTITY, vec![group.into()]);
        let project = Project::new(root).expect("a project");
        let session = Session::with_directory(project, sample_catalog());
        let group = Id::new(2).expect("group id");
        let header = describe(&session, group, Lang::En).expect("a header");
        assert_eq!(header.word, Message::ContainerRoleGroup);
        assert_eq!(header.name, "81_1");
        assert_eq!(header.identity.as_deref(), Some("1 child: Shelf"), "the summary names the child");
        assert!(header.enter, "a group offers the enter action");
    }

    #[test]
    fn a_panel_header_names_its_thickness_and_material() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = project
            .add_panel(
                root,
                "Board",
                PanelNominalSize::new(millimetres(600), millimetres(400)).expect("size"),
                Some(sample_material_id()),
                millimetres(18),
                Placement::IDENTITY,
            )
            .expect("a panel");
        let session = Session::with_directory(project, sample_catalog());
        let header = describe(&session, panel, Lang::En).expect("a header");
        assert_eq!(header.word, Message::TreeFilterPanel);
        assert_eq!(header.name, "Board");
        assert_eq!(header.identity.as_deref(), Some("18 mm · Chipboard"));
        assert!(!header.enter, "a leaf has no group to enter");
    }

    /// Draws the header and returns the texts, the painted glyph count and the frame.
    fn draw(ctx: &egui::Context, session: &Session, id: Id, width: f32) -> (Vec<String>, usize, egui::FullOutput) {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 120.0));
        let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            ui.set_width(width);
            let _ = show(ui, session, id);
        });
        output.textures_delta.clear();
        let mut texts = Vec::new();
        let mut images = 0;
        fn walk(shape: &egui::Shape, texts: &mut Vec<String>, images: &mut usize) {
            match shape {
                egui::Shape::Text(text) => texts.push(text.galley.text().to_owned()),
                egui::Shape::Mesh(_) => *images += 1,
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, texts, images);
                    }
                }
                _ => {}
            }
        }
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts, &mut images);
        }
        (texts, images, output)
    }

    #[test]
    fn the_header_draws_the_kind_word_the_name_and_the_glyph() {
        let ctx = ctx();
        let (session, kinds) = session_with_every_kind();
        for (kind, id) in kinds {
            let (texts, images, _) = draw(&ctx, &session, id, 300.0);
            let word = kind.word().text(Lang::En);
            assert!(texts.iter().any(|text| text == word), "{kind:?} draws `{word}`: {texts:?}");
            assert!(images >= 1, "{kind:?} paints its glyph");
            let header = describe(&session, id, Lang::En).expect("a header");
            assert!(texts.iter().any(|text| text.contains(&header.name)), "{kind:?} draws its name: {texts:?}");
        }
    }

    #[test]
    fn the_header_does_not_repeat_a_name_that_is_its_own_identity() {
        let ctx = ctx();
        let mut project = sample_project();
        let root = project.root().id();
        let object = project
            .add_object(
                root,
                "Board 100 × 100 × 100 mm",
                Placement::IDENTITY,
                Geometry::mesh(testkit::cube_mesh(millimetres(100))),
            )
            .expect("an object");
        let session = Session::with_directory(project, sample_catalog());
        let header = describe(&session, object, Lang::En).expect("a header");
        assert_eq!(header.identity, None, "the readable identity is the name itself");
        let (texts, _, _) = draw(&ctx, &session, object, 300.0);
        assert_eq!(texts.iter().filter(|text| text.contains("Board 100")).count(), 1, "{texts:?}");
    }

    #[test]
    fn the_header_stays_inside_the_narrowest_panel() {
        let ctx = ctx();
        let (session, kinds) = session_with_every_kind();
        let wide = 200.0_f32;
        for (kind, id) in kinds {
            let (_, _, output) = draw(&ctx, &session, id, wide);
            let mut max_x = 0.0_f32;
            fn walk(shape: &egui::Shape, max_x: &mut f32) {
                match shape {
                    egui::Shape::Text(text) => {
                        *max_x = max_x.max(text.pos.x + text.galley.size().x);
                    }
                    egui::Shape::Rect(rect) => {
                        *max_x = max_x.max(rect.rect.right());
                    }
                    egui::Shape::Mesh(mesh) => {
                        *max_x = max_x.max(mesh.calc_bounds().right());
                    }
                    egui::Shape::Vec(shapes) => {
                        for shape in shapes {
                            walk(shape, max_x);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &output.shapes {
                walk(&clipped.shape, &mut max_x);
            }
            assert!(max_x <= wide + 0.5, "{kind:?} overflows the narrow panel: {max_x} > {wide}");
        }
    }

    #[test]
    fn pressing_enter_group_returns_the_group_and_writes_no_revision() {
        let ctx = ctx();
        let shelf = Panel::new(
            Id::new(3).expect("child"),
            "Shelf",
            PanelNominalSize::new(millimetres(600), millimetres(400)).expect("size"),
            None,
            millimetres(18),
            Placement::IDENTITY,
        )
        .expect("panel");
        let group = Container::new(Id::new(2).expect("group"), "81_1", Placement::IDENTITY, vec![shelf.into()]);
        let root = Container::new(Id::new(1).expect("root"), "Root", Placement::IDENTITY, vec![group.into()]);
        let session = Session::with_directory(Project::new(root).expect("a project"), sample_catalog());
        let id = Id::new(2).expect("group");
        let before = session.project().revision();
        let (texts, _, output) = draw(&ctx, &session, id, 300.0);
        let enter = Message::InspectorEnterGroup.text(Lang::En);
        assert!(texts.iter().any(|text| text == enter), "{texts:?}");
        let at = output
            .platform_output
            .accesskit_update
            .as_ref()
            .and_then(|update| {
                update.nodes.iter().find_map(|(_, node)| {
                    if node.label() == Some(enter) {
                        let bounds = node.bounds()?;
                        Some(pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
                    } else {
                        None
                    }
                })
            })
            .expect("the enter button is in the accessibility tree");
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 120.0));
        let mut entered = None;
        let frames = vec![
            vec![Event::PointerMoved(at)],
            vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
            vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        ];
        for events in frames {
            let output = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                ui.set_width(300.0);
                let action = show(ui, &session, id);
                if action.is_some() {
                    entered = action;
                }
            });
            output.drop_without_applying_deltas();
        }
        assert_eq!(entered, Some(id), "the enter button returns the group");
        assert_eq!(session.project().revision(), before, "the header wrote no revision");
    }
}
