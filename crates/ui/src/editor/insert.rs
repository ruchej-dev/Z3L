//! The insertion arm: the catalogue record the next click places, and where it lands.
//!
//! Placing a bought thing — a hinge, a leg, a rail — is one gesture: the record is chosen, then the
//! pointer names the place and one `catalogue.insert` writes the instance (ADR 0149). The editor
//! holds only *which* record is in hand; the parent is the armed container every creation lands in
//! (ADR 0056), and the point, the ghost and the click are the shell's.
//!
//! The arm is view state and writes nothing: choosing a second record replaces the first, a second
//! tool ends the arm, and Escape drops it with no undo entry to pay for. It survives its own commit,
//! because a workshop hangs four hinges and a row of shelf pins in one run — the same rule the
//! program whose behaviour our domain follows states for an accessory command: it keeps working
//! until Escape ends it.
//!
//! The class names the surface a fitting clings to (O31): a support clings to a face and slides
//! along it, an inset foot to an edge, a rail spans a niche's two walls, a runner hangs on an
//! underside, and a class naming none stays free. The arm holds the preview and the sentence that
//! refuses a surface the class does not name.

use engine::{NodeRules, OnMissingModel};
use geom::DVec3;
use model::{Attach, ClassCode, Contact, ContactPlane, ContactSet, Id, ItemId, MAX_CONTACT_TILT_MILLIDEGREES};
use text::{Lang, Message};

use super::Editor;

/// What kind of surface the pointer names, as the insertion arm reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InsertSurface {
    /// The surface kind under the pointer: a face, an edge, a niche, an underside, or free space.
    pub attach: Attach,
    /// The point on the surface, in world millimetres.
    pub point: DVec3,
    /// The surface's outward unit normal.
    pub normal: DVec3,
    /// The two side walls a niche spans between, in world millimetres.
    pub walls: Option<(DVec3, DVec3)>,
    /// The class of the node the surface belongs to, or unclassified for a free plane.
    pub host: ClassCode,
    /// The node that owns the surface, when the pointer met a real host; absent on a free plane.
    pub host_id: Option<Id>,
}

/// What the next click would place, as the arm sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct InsertPreview {
    /// The record in hand.
    pub item: ItemId,
    /// The point the part clings to: a face point, an edge point, a niche midpoint or a free point.
    pub anchor: DVec3,
    /// The two wall ends a niche fitting spans.
    pub walls: Option<(DVec3, DVec3)>,
    /// The normal of the surface anchored on.
    pub normal: DVec3,
    /// The attachment the preview was accepted for.
    pub attach: Attach,
    /// The contact plane of the record in hand, when one is named.
    pub plane: Option<ContactPlane>,
    /// The host node when the record's contact plane met a real face.
    pub host_id: Option<Id>,
}

/// Why the surface under the pointer cannot take the record in hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertRefusal {
    /// The class attaches to one surface and the pointer named another.
    WrongSurface {
        /// The surface the class asks for.
        required: Contact,
        /// The surface the pointer named.
        found: Attach,
    },
    /// The class may not sit on the host class under the pointer.
    WrongHost {
        /// The class of the record in hand.
        class: ClassCode,
        /// The class of the host under the pointer.
        host: ClassCode,
    },
    /// A niche fitting needs the two walls of an opening.
    NoNicheWalls,
    /// The record's contact plane does not oppose the surface normal under the pointer.
    NonOpposing,
}

impl InsertRefusal {
    /// The refusal in the person's language.
    pub fn sentence(self, lang: Lang) -> String {
        match self {
            Self::WrongSurface { required, found } => Message::InsertWrongSurface
                .with(lang, [required.label().text(lang), found.label().text(lang), required.label().text(lang)]),
            Self::WrongHost { class, host } => {
                let name = class.label().map_or_else(|| class.to_string(), |label| label.text(lang).to_owned());
                let host = host.to_string();
                Message::InsertWrongHost.with(lang, [name.as_str(), host.as_str()])
            }
            Self::NoNicheWalls => Message::InsertNoNicheWalls.text(lang).to_owned(),
            Self::NonOpposing => Message::InsertNonOpposing.text(lang).to_owned(),
        }
    }
}

/// The record the next click of the insertion tool places.
///
/// `item` is `None` while the tool is armed and the card has not chosen a record yet: the arm has to
/// exist first, because the card that offers the records is the armed tool's own (O14).
#[derive(Clone, Debug, PartialEq)]
pub struct InsertArm {
    /// The record in hand, or `None` until one is chosen on the tool card.
    pub item: Option<ItemId>,
    /// Whether this arm is the fitting tool: it offers only fitting records and commits
    /// `catalogue.fitting.create` (U251).
    pub fitting: bool,
    /// Where the record's class attaches; a class naming none stays free.
    pub attach: Attach,
    /// The class of the record in hand, when one is chosen; its contact and host rules decide the
    /// accepted surface.
    pub class: Option<ClassCode>,
    /// The contact plane record of the asset in hand, when it carries one.
    pub plane: Option<ContactPlane>,
    /// The live preview the surface under the pointer accepted, or `None`.
    preview: Option<InsertPreview>,
    /// Why the last surface was refused, cleared when a surface is accepted or the arm ends.
    refusal: Option<InsertRefusal>,
    /// Whether the record in hand names no part model in the library (O33).
    pub missing_model: bool,
    /// What a click on a model-less record does: place the phantom or wait for a model.
    pub on_missing_model: OnMissingModel,
}

impl InsertArm {
    /// Offers the surface under the pointer to the armed record.
    ///
    /// The preview clings to the surface the class names and follows every next point along it; a
    /// surface the class does not name is refused with the sentence the card shows. A class that
    /// names no surface stays free and follows any point. Answers whether a preview was accepted.
    pub fn offer_insert_surface(&mut self, surface: InsertSurface) -> bool {
        let Some(item) = self.item else {
            self.preview = None;
            self.refusal = None;
            return false;
        };
        if let Some(plane) = &self.plane
            && !opposes_plane(plane, &surface)
        {
            self.preview = None;
            self.refusal = Some(InsertRefusal::NonOpposing);
            return false;
        }
        if let Some(class) = self.class {
            let rules = NodeRules::of_code(class);
            if rules.allow_host(surface.host).is_err() {
                self.preview = None;
                self.refusal = Some(InsertRefusal::WrongHost { class, host: surface.host });
                return false;
            }
            let contacts = rules.contact();
            if contacts.is_empty() {
                self.preview = Some(InsertPreview {
                    item,
                    anchor: surface.point,
                    walls: None,
                    normal: surface.normal,
                    attach: Attach::Free,
                    plane: self.plane.clone(),
                    host_id: surface.host_id,
                });
                self.refusal = None;
                return true;
            }
            if !accepts(contacts, &surface) {
                let required = required_contact(contacts);
                self.preview = None;
                self.refusal = Some(InsertRefusal::WrongSurface { required, found: surface.attach });
                return false;
            }
            if surface.attach == Attach::Niche {
                return self.accept_niche(item, &surface);
            }
            self.preview = Some(InsertPreview {
                item,
                anchor: surface.point,
                walls: None,
                normal: surface.normal,
                attach: surface.attach,
                plane: self.plane.clone(),
                host_id: surface.host_id,
            });
            self.refusal = None;
            return true;
        }
        if self.attach == Attach::Free {
            self.preview = Some(InsertPreview {
                item,
                anchor: surface.point,
                walls: None,
                normal: surface.normal,
                attach: Attach::Free,
                plane: self.plane.clone(),
                host_id: surface.host_id,
            });
            self.refusal = None;
            return true;
        }
        if surface.attach != self.attach {
            let required = contact_of_attach(self.attach);
            self.preview = None;
            self.refusal = Some(InsertRefusal::WrongSurface { required, found: surface.attach });
            return false;
        }
        if self.attach == Attach::Niche {
            return self.accept_niche(item, &surface);
        }
        self.preview = Some(InsertPreview {
            item,
            anchor: surface.point,
            walls: None,
            normal: surface.normal,
            attach: self.attach,
            plane: self.plane.clone(),
            host_id: surface.host_id,
        });
        self.refusal = None;
        true
    }

    /// Accepts a niche surface when the opening carries its two walls.
    fn accept_niche(&mut self, item: ItemId, surface: &InsertSurface) -> bool {
        let Some((left, right)) = surface.walls else {
            self.preview = None;
            self.refusal = Some(InsertRefusal::NoNicheWalls);
            return false;
        };
        self.preview = Some(InsertPreview {
            item,
            anchor: (left + right) / 2.0,
            walls: Some((left, right)),
            normal: surface.normal,
            attach: Attach::Niche,
            plane: self.plane.clone(),
            host_id: surface.host_id,
        });
        self.refusal = None;
        true
    }

    /// Drops the preview and the refusal when the pointer names no surface.
    pub fn clear_insert_surface(&mut self) {
        self.preview = None;
        self.refusal = None;
    }

    /// The accepted preview, `None` while the pointer names no surface the class takes.
    pub fn insert_preview(&self) -> Option<InsertPreview> {
        self.preview.clone()
    }

    /// The refusal of the current surface, in words for the status line or the card.
    pub fn insert_refusal(&self, lang: Lang) -> Option<String> {
        self.refusal.map(|refusal| refusal.sentence(lang))
    }
}

/// Whether an item's contact plane normal opposes the host face normal within tolerance.
fn opposes_plane(plane: &ContactPlane, surface: &InsertSurface) -> bool {
    let normal = match surface.normal.try_normalize() {
        Some(normal) => normal,
        None => return false,
    };
    let tolerance = (MAX_CONTACT_TILT_MILLIDEGREES as f64 / 1000.0).to_radians().cos();
    plane.normal().dot(-normal) >= tolerance
}

/// Whether the class's contact set accepts the surface under the pointer.
fn accepts(contacts: ContactSet, surface: &InsertSurface) -> bool {
    match surface.attach {
        Attach::Face => {
            let top = surface.normal.z > 0.5 && contacts.contains(Contact::Surface);
            let bottom = surface.normal.z < -0.5 && contacts.contains(Contact::Underside);
            top || bottom || contacts.contains(Contact::Face)
        }
        Attach::Edge => contacts.contains(Contact::Edge),
        Attach::Niche => contacts.contains(Contact::Niche),
        Attach::Underside => contacts.contains(Contact::Underside),
        Attach::Free => {
            contacts.contains(Contact::Floor)
                || contacts.contains(Contact::Ceiling)
                || contacts.contains(Contact::Surface)
                || contacts.contains(Contact::Wall)
        }
    }
}

/// The first contact surface of the set, for a refusal's sentence.
fn required_contact(contacts: ContactSet) -> Contact {
    contacts.iter().next().unwrap_or(Contact::Face)
}

/// The contact a legacy attach expectation names.
fn contact_of_attach(attach: Attach) -> Contact {
    match attach {
        Attach::Face => Contact::Face,
        Attach::Edge => Contact::Edge,
        Attach::Niche => Contact::Niche,
        Attach::Underside => Contact::Underside,
        Attach::Free => Contact::Surface,
    }
}

impl Editor {
    /// Arms the insertion tool, keeping the record a second arm already holds.
    ///
    /// Every other pointer mode is left, so the next click places an instance rather than drawing,
    /// filling or selecting. Arming again is the same tool in the same hand — the record chosen
    /// before survives, because a maker who reopens the menu is not undoing that choice.
    pub fn arm_insertion(&mut self) {
        self.arm_insert_mode(false);
    }

    /// Arms the fitting insertion tool: the card lists only fitting records and the click writes
    /// `catalogue.fitting.create` (U251).
    pub fn arm_fitting(&mut self) {
        self.arm_insert_mode(true);
    }

    /// Arms the generic insertion tool in `parent` for the open frame/group menu's Add accessory
    /// row (U262): the card offers catalogue records and interior assets and the next click writes
    /// one `catalogue.insert` into that container.
    pub fn arm_accessory_creation(&mut self, project: &model::Project, parent: Id) {
        self.arm_creation(project, parent);
        self.arm_insertion();
    }

    /// Arms one insertion mode, keeping the hand only when the same mode was already armed.
    fn arm_insert_mode(&mut self, fitting: bool) {
        let (item, attach, class, plane, missing_model, on_missing_model) = match self.insert.as_ref() {
            Some(arm) if arm.fitting == fitting => {
                (arm.item, arm.attach, arm.class, arm.plane.clone(), arm.missing_model, arm.on_missing_model)
            }
            Some(arm) => (None, Attach::Free, None, None, false, arm.on_missing_model),
            None => (None, Attach::Free, None, None, false, OnMissingModel::Phantom),
        };
        self.leave_pointer_modes();
        self.insert = Some(InsertArm {
            item,
            fitting,
            attach,
            class,
            plane,
            preview: None,
            refusal: None,
            missing_model,
            on_missing_model,
        });
    }

    /// The armed insertion, or `None` when the next click is not a placement.
    pub fn insert_arm(&self) -> Option<&InsertArm> {
        self.insert.as_ref()
    }

    /// Puts `item` in the arm's hand, keeping the tool armed.
    ///
    /// A record chosen on the card is the gesture's own question: the tool stays armed, the ghost
    /// follows the pointer and the click places the record, so choosing another one is one press and
    /// not a new tool.
    pub fn set_insert_item(&mut self, item: ItemId) {
        if let Some(arm) = self.insert.as_mut() {
            if arm.item != Some(item) {
                arm.preview = None;
                arm.refusal = None;
            }
            arm.item = Some(item);
        }
    }

    /// Sets where the record in hand attaches, read from its class row.
    ///
    /// This legacy setter carries one fitting surface without a class; the shell's insertion path
    /// sets the whole record class through [`Editor::set_insert_class`] so the contact set and the
    /// allowed host classes decide together.
    pub fn set_insert_attach(&mut self, attach: Attach) {
        if let Some(arm) = self.insert.as_mut()
            && (arm.attach != attach || arm.class.is_some())
        {
            arm.attach = attach;
            arm.class = None;
            arm.preview = None;
            arm.refusal = None;
        }
    }

    /// Sets the contact plane of the asset in hand, when its part document carries one.
    pub fn set_insert_plane(&mut self, plane: Option<ContactPlane>) {
        if let Some(arm) = self.insert.as_mut()
            && arm.plane != plane
        {
            arm.plane = plane;
            arm.preview = None;
            arm.refusal = None;
        }
    }

    /// The contact plane of the record in hand, when one is named.
    pub fn insert_plane(&self) -> Option<&ContactPlane> {
        self.insert.as_ref().and_then(|arm| arm.plane.as_ref())
    }

    /// Sets the class of the record in hand, which decides its contact surfaces and hosts.
    pub fn set_insert_class(&mut self, class: Option<ClassCode>) {
        if let Some(arm) = self.insert.as_mut()
            && arm.class != class
        {
            arm.class = class;
            arm.attach = class.map_or(Attach::Free, |class| {
                if class.contact().contains(Contact::Niche) { Attach::Niche } else { Attach::Free }
            });
            arm.preview = None;
            arm.refusal = None;
        }
    }

    /// Where the record in hand attaches.
    pub fn insert_attach(&self) -> Option<Attach> {
        self.insert.as_ref().map(|arm| arm.attach)
    }

    /// Offers the surface under the pointer to the armed record.
    pub fn offer_insert_surface(&mut self, surface: InsertSurface) -> bool {
        self.insert.as_mut().is_some_and(|arm| arm.offer_insert_surface(surface))
    }

    /// Drops the preview and the refusal when the pointer names no surface.
    pub fn clear_insert_surface(&mut self) {
        if let Some(arm) = self.insert.as_mut() {
            arm.clear_insert_surface();
        }
    }

    /// The accepted preview, `None` while the pointer names no surface the class takes.
    pub fn insert_preview(&self) -> Option<InsertPreview> {
        self.insert.as_ref().and_then(InsertArm::insert_preview)
    }

    /// The refusal of the current surface, in words for the status line or the card.
    pub fn insert_refusal(&self, lang: Lang) -> Option<String> {
        self.insert.as_ref().and_then(|arm| arm.insert_refusal(lang))
    }

    /// Records whether the record in hand holds a part model; a model-less one warns before a click.
    pub fn set_insert_missing_model(&mut self, missing: bool) {
        if let Some(arm) = self.insert.as_mut() {
            arm.missing_model = missing;
        }
    }

    /// Chooses what a click on a model-less record does.
    pub fn set_insert_on_missing(&mut self, choice: OnMissingModel) {
        if let Some(arm) = self.insert.as_mut() {
            arm.on_missing_model = choice;
        }
    }

    /// What a click on a model-less record does.
    pub fn insert_on_missing(&self) -> Option<OnMissingModel> {
        self.insert.as_ref().map(|arm| arm.on_missing_model)
    }

    /// Whether the record in hand names no model in the library.
    pub fn insert_missing_model(&self) -> bool {
        self.insert.as_ref().is_some_and(|arm| arm.missing_model)
    }

    /// Replaces the armed insertion after the shell offered it a surface.
    pub fn set_insert_arm(&mut self, arm: InsertArm) {
        if self.insert.is_some() {
            self.insert = Some(arm);
        }
    }

    /// Drops the insertion tool; the next click selects again.
    pub fn cancel_insertion(&mut self) {
        self.insert = None;
    }
}
