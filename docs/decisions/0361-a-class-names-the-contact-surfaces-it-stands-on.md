# 0361. A class names the contact surfaces it stands on

- Status: Accepted
- Date: 2026-12-20

## Context

Interior props and fixtures — a pendant, a faucet, a vase, a plant, a fruit bowl, a stack of books,
beside the existing chair, table, sink, extractor and handle rows — need placement rules: what
surface they stand on or cling to, which axes the move tool may drag them along, and which host
classes may carry them. The class registry only knew `mount` for products (floor or wall) and
`attach` for fittings (face, edge, niche, underside, free), so a pendant could not say "ceiling or a
permitted panel underside", a decor object could not say "a horizontal top surface", and the move
tool read a hard-coded product-floor assumption.

## Decision

- **A `contact` trait is a set of surfaces** (`ContactSet`, `Contact::Floor`, `Wall`, `Ceiling`,
  `Underside`, `Surface`, `Face`, `Edge`, `Niche`). It is stored in `TraitSet` beside the existing
  traits; `mount` and `attach` remain for the rows written before this change and their surfaces are
  folded into `contact()` so one accessor answers what a class may stand on. An empty set is a free
  class. `ContactSet::keeps_height` is true when the whole set is horizontal support — floor,
  ceiling, underside or top surface — and false for wall, face, edge, niche or free.
- **Interior family `85`** (`interior`, «Интерьер») holds six bought components with contact sets
  and host lists: pendant (`85.01`: ceiling and underside, hosted by horizontal panels `10.11` and
  cabinets `10.01`), faucet (`85.02`: top surface, hosted by worktop `20.01`), vase (`85.03`: floor
  or top surface), plant (`85.04`: floor or top surface), fruit bowl (`85.05`: top surface) and
  books (`85.06`: top surface). Existing chair `80.01`, stool `80.02`, table `30.01.01`, sink
  `60.01`, extractor `60.04` and handle `50.04` keep their codes: chair and table are floor
  contacts, sink accepts only `20.01`, handle clings to `10.2` on a face.
- **Move reads the contact trait.** `Project::keeps_height` no longer checks `container.is_product`
  and `Mount::Floor`; it asks the node class whether its contact set keeps its height, so a chair
  moves only in the floor plane and a pendant or a tabletop object keeps its contact plane, while a
  wall cabinet, a fitting on a face and a free class travel on all three axes.
- **Insertion reads the contact set and host classes.** `InsertSurface` carries the host node's
  class; `InsertArm` is handed the record's class and refuses a surface the contact set does not
  admit (`WrongSurface`) and a host class the row does not accept (`WrongHost`). Flattening a
  container into its parent reads the same host rule before it reparents the children.
- **Documentation and tests.** `docs/domain/classes.md` gains the `contact` trait, family `85` and
  its six-row table; the registry/document-table test checks the declared contact set and the
  derived one for every old row. The registry, class-rule, move-rule and insertion tests assert the
  pendant, chair, sink and handle rules and both languages of the new labels.

## Consequences

- A class row now says where an object may stand as data, so H3's contact plane can read the same
  set and host list for its normal and host binding.
- Existing rows keep their codes and behavior: their old `mount`/`attach` values derive the same
  contact set, and the export table's `mount` column stays unchanged until a later export revision
  carries the new trait.
