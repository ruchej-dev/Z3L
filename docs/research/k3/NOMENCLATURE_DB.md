# The K3 nomenclature base: how to read it, and when to look

Status: research runbook. The K3-Mebel nomenclature library is a **second prior-art corpus** beside
`k3Wiki/`, and unlike the wiki it is a live SQL Server database, not a text file. This document says
how a session attaches a copy of it, what its 54 tables are, what we took from it, and — the part
that matters most — **when it is worth opening**. Nothing in this document may be copied into the
program, its data files, its tests, its interface text or its documentation: `AGENTS.md` §4.6 rules on
that, and a database schema is a file format like any other. What leaves this corpus is our
understanding, written in our own words.

The tool this runbook drives is [`k3db.py`](k3db.py). It is read-only by construction: it refuses any
statement naming `insert`, `update`, `delete`, `merge`, `drop`, `alter`, `create`, `truncate` or `exec`
before it is sent, and runs every other one under `READ UNCOMMITTED`. Like the rest of this folder it
is never built, imported or run by Z3L (§2 of `AGENTS.md`: Rust only; a research script is not a
runtime of the product).

## 1. What the base is, and what it is not

The base is the **nomenclature library** of a workshop that works in K3-Mebel: what it buys, the
properties of those things, the parametric prototypes a product is generated from, and the catalogue
of ready models. It is not a project: there are no panels, no assemblies, no machining, no toolpaths
and no order in it. A position's geometry is a `.k3` file named by a property, and its machining is a
macro. This matters twice over: it is why the base is worth reading at all (it is the domain's
vocabulary), and why reading it can never tell us how their *document* is built.

Two files were measured, both from `GeoS/K3-Mebel PKM 8.0/Base/` on the owner's Windows partition:

| File | Attached as | What it is |
|---|---|---|
| `NGuidesSQLKM.mdf` + `NGuidesSQLKM_log.ldf` (2021) | `K3` | the full commercial library: 8417 positions, 219 properties, 3 supplier libraries (Стандартная, Кромка Egger, ЛДСП Egger) |
| `NGuidesSQLNew.mdf` + `NGuidesSQLNew_log.ldf` (2023) | `K3New` | the starter library: 3818 positions, 229 properties, one supplier library |

`New` carries ten properties `KM` does not — `PetlAngCr`, `PetlAngOpen`, `PetlMPID`, `PetlMPshift`,
`PetlMPup`, `PetlTypeN`, `HingSerial`, `HangerOutside`, `Supplier`, `TextureF` — which is the clearest
evidence of how the base grows: hinges got a parameter set of their own, and a position got a supplier.

## 2. Attaching a copy

The `.mdf` is a SQL Server file and cannot be read without a server. A throwaway container is enough;
the originals are only ever **copied**, because attaching a database rewrites its copy (the two files
are version 706 = SQL Server 2008 R2, and SQL Server 2019 upgrades them in place on attach).

```sh
# 0. one-time: the tool's dependency, in a venv outside the tree
uv venv /tmp/k3db-probe/.venv -p 3.14
VIRTUAL_ENV=/tmp/k3db-probe/.venv uv pip install pymssql       # a wheel, no compiler needed

# 1. copy the files (never attach the originals) and let the container's user write them
BASE='/run/media/alx/win10/GeoS/K3-Mebel PKM 8.0/Base'
mkdir -p /tmp/k3db-probe/base
cp "$BASE/NGuidesSQLKM.mdf" "$BASE/NGuidesSQLKM_log.ldf" /tmp/k3db-probe/base/
chmod -R a+rwX /tmp/k3db-probe/base

# 2. a server, on a port of its own (14333, so 1433 stays free)
docker run -d --name k3mssql \
  -e ACCEPT_EULA=Y -e MSSQL_SA_PASSWORD='K3Probe#Temp2019' -e MSSQL_PID=Developer \
  -p 14333:1433 -v /tmp/k3db-probe/base:/import \
  mcr.microsoft.com/mssql/server:2019-latest
docker logs k3mssql | tail -3        # wait for "Recovery is complete"

# 3. attach the copy
docker exec k3mssql /opt/mssql-tools18/bin/sqlcmd -S localhost -U sa -P 'K3Probe#Temp2019' -C -Q "
CREATE DATABASE [K3] ON
  (FILENAME='/import/NGuidesSQLKM.mdf'),
  (FILENAME='/import/NGuidesSQLKM_log.ldf') FOR ATTACH;"
# "Converting database 'K3' from version 706 to the current version 904" -- the copy only

# 4. read it
cd /tmp/k3db-probe
K3DB_HOST=127.0.0.1 K3DB_PORT=14333 K3DB_USER=sa \
K3DB_PASSWORD='K3Probe#Temp2019' K3DB_NAME=K3 \
  .venv/bin/python <repo>/docs/research/k3/k3db.py info

# 5. teardown: the container and the copies are disposable
docker rm -f k3mssql && rm -rf /tmp/k3db-probe
```

`FOR ATTACH` needs both the `.mdf` and its log. An `.mdf` whose log is lost attaches with
`FOR ATTACH_REBUILD_LOG` instead, at the cost of the uncommitted tail — the `New` pair has both files,
so this was not needed. `K3DB_TDS=7.3` is the knob for a server the default TDS is too new for.

## 3. When to look — and when not to

**Look, before the first edit, when the question is about the domain's own vocabulary and our tree
cannot answer it.** Concretely:

- *What facts does a workshop keep about a thing it buys?* — `NProperties` (219 rows: every attribute
  a furniture library ever needed) is the best checklist we have for gaps in our own property
  vocabulary. §6 lists the ones that earned their place.
- *What does an operation, an end treatment or a hardware set consist of?* — a prototype's parameter
  list (`TProtoPar`) and its meanings (`TProtoParMean`) answer what a number is *for*, which prose in
  a wiki does not.
- *How big is the domain?* — row counts told us, for instance, that a bought drawer is a matrix of
  sizes and colours rather than one thing, which is the whole argument of
  [ADR 0273](../../decisions/0273-a-bought-system-is-one-record-and-a-variant-matrix.md).
- *Is a shape we are inventing already known to be wrong?* — `NGoods` (599 records holding two
  different things at once) is the counter-example we keep, so no session builds a record per size.

**Do not look** for: our schema (`AGENTS.md` §4.9 — the domain is designed here, not read off another
program), our file format, our interface, or anything to copy. Do not read `.k3` files or the macros
the base names: those are their program and their code, and §4.6 puts them out of bounds. Do not turn a
finding into a field without asking the owner (§8 of `AGENTS.md`): this base describes *their*
product, and their choices are prior art, not a specification.

The rule in one sentence: **open the base when the question is "what is true about furniture making",
never when it is "what should our code look like".** A finding is written into `plan/notes/<ID>.md`
in our own words, naming the table it came from.

## 4. The device of the base: 54 tables in four families

| Family | Tables | What it says |
|---|---|---|
| **Nomenclature** | `NNomenclature` (8417) · `NProperties` (219) · `NTypes` (15) · `NPropertyValues` (42047) · `NMatKinds` (48) · `NGoodKinds` (88) · `NGoods` (599) · `NSubstitutions` (426) · `NOrderedProp` + values · `NStatuses`, `NPropMode` | an entity/attribute/value store: nine columns per position, every other fact a typed row |
| **Prototypes** | `TProto` (148) · `TProtoPar` (3158) · `TProtoParType` (134) · `TProtoParMean` (8) · `TProtoSubst` (19244) · `TProtoCategory` (11) · `TUsedFor` (78) · `TProtoLib` | the parametric layer: a generator macro per prototype, a parameter list, and dictionaries that turn integer values into words |
| **Catalogue** | `TCatalogs` (6) → `TK3Groups` (73) → `TCatalogModels` (1030) → `TModelsPar` (21926) | the sales catalogue: a model is a prototype plus a frozen parameter set plus an article, a price and a `.k3` file |
| **Bookkeeping** | `ConnectedLibraries`, `Versions` (173), `mplDBConst` (20), `mlGoodKinds`, `mlGoodMatKinds`, `NVirt` (14) | `ConnectionLibraryID` on **every** table (several supplier libraries in one base), a described data-migration ledger, global constants, and two tables that translate between two taxonomies of the same thing |

Three observations that are worth the reader's time:

- **Their identity is a GUID, never a name.** The same decor appears twice with different articles;
  a match by text is a defect waiting to happen. Our `ExternalKey` with its uniqueness refusal
  (`catalogue.rs`, `CatalogError::ExternalKeyClaimed`) is the right answer to that, and this base is
  why.
- **`TProtoSubst` is keyed by `(ParType, Value)`, but the values were copied between types**: code
  `2302` is «Зеркало 4 бронза» for «Материал деталей» and joins a façade for «Типы ящиков». A number
  that is a reference to nothing is not a reference.
- **`Versions` is a ledger of data patches with a sentence each** («свойство Density», «удаление
  кратных моделей с 2958 по 2969»). Their library is edited by described, numbered patches — the same
  habit our `CHANGELOG.md` keeps for behaviour, kept for data.

## 5. What we refuse to take

The assembly-units directory (`NGoods`, 599 records, 88 kinds) is the most useful thing here and the
one we must not copy. Two different things live in one table:

- **system forms** — «Komandor алюминиевая раздвижная AGAT», «Ящик Тандембокс»: one record per
  supplier system, each with its own fit numbers (`ToleranceX/Z`, `ShiftX/Y/Z`, `FixOrder`,
  `FixDetail`, `HFX..HFZ`, `SpotTolerance`), its own material list (`NomID1..3`, `AccessID`,
  `ListMat`) and its own `.k3` + macro. **This half is a good idea**: an element form owns its
  numbers, not the product.
- **stamped size variants** — «Корзина 3-х уровн. для белья 360 мм» / «…500 мм», «Ширина 600 мм»,
  «Сечение 16x100»: 347 of the 599 records carry a `.k3` model file and **only 27 carry a size
  property**, because the size went into the name. The directory became a cache of the generator's
  output, and a query for "what do I have at 500 mm" is a `LIKE`.

Around it sit the shims the duplication forced: `mlGoodKinds` (29) and `mlGoodMatKinds` (51) translate
between two taxonomies that both contain «Кромка» and «Фасад»; `NSubstGoods` (1948) joins a
`(property, dictionary code)` to a `(good, .k3 file)`; `NSubstNomenclature` holds zero rows;
`NVirt` (14) keeps "virtual" forms that exist only to be generated. Their own sales catalogue got the
same problem right (`TCatalogModels` = prototype + frozen parameters + price, 1030 rows on 148
prototypes) — the parts bin is where they did not.

The shape we take instead is written down in
[`docs/domain/nomenclature.md`](../../domain/nomenclature.md) §11.1 and
[ADR 0273](../../decisions/0273-a-bought-system-is-one-record-and-a-variant-matrix.md): **one record
per system, the axes declared as data, the articles and prices imported as a matrix, and geometry
parameterised** — no record per size.

## 6. The facts that earned a place in our vocabulary

Read from `NProperties`, in the workshop's own words; each is either shipped in the starter package or
named in the domain documents:

| Fact | Their rows | Where it is ours |
|---|---|---|
| Grain along and across the sheet, isotropy, flexible board | `GabX`, `GabY`, `Isotropy`, `IsFlexible`, `RotateTexture` | still open — `nomenclature.md` §18.4, and the order package writes `grain = none` |
| Sheet format and thickness, waste and markup coefficients | `GabX/GabY`, `Thickness`, `WasteCoeff`, `PriceCoeff` | `sheet`, `sheet-material` sets; the coefficients are workshop numbers |
| An edge chosen per role, not per edge | «Кромка для панелей корпуса» / «…фасадов» + `ParMean` | `docs/domain/panels.md` §5 (per edge); a per-role default is not built |
| Edge marking on a drawing | `NeedTechTrim`, `znakKrom`, `znakKromDuble`, `znakKromIndex`, `BandColor`, `CutSide` | panels §5, §8 — the drawing vocabulary is not built yet |
| Grooves as a numbered set | `SlotH1..SlotH8`, `SlotW1..SlotW8` | a panel's machining is a list of operations; the set is not a data shape of ours |
| A drawer described by its box | `B_Hmax`, `B_Dvr`, `BoxOts`, `B_ZBok`, `B_Bmin`, `B_ZDown`, `B_ZUp` | `docs/domain/fasteners.md`, `technology.md` |
| A fastener distribution rule as one value | `HOType`, `HOLLeft`, `HOLRight`, `HOLStep`, `HONumb`, `HOMarg`, `HOTable` | rule tables (`crates/catalog/src/rule.rs`) — ours is a table, theirs is a tuple |
| Tolerance in three axes | `ToleranceX`, `ToleranceY`, `ToleranceZ` | workshop standards (`crates/model/src/profile.rs`) |
| A length bought in whole multiples | `cut-multiple` | shipped, ADR 0267 |
| Units a position is priced in | п/м, кв.м, куб.м, шт, кг, компл., н/и | the unit registry, with a closed quantity in code — ours is stricter |
| A price with a currency | *absent* — `Price` is a bare `float` | `catalog::Price` with an ISO 4217 currency and a source, ADR 0120 |

## 7. The questions the base answered in one query

| Question | Query |
|---|---|
| what is in this base at all | `k3db.py info`, `k3db.py tables` |
| does any attribute mention grain, waste, a groove | `k3db.py find grain` (searches table *and* column names) |
| what does the shop call this thing | `k3db.py sql "SELECT Ident, name, TypeID FROM NProperties ORDER BY ID"` |
| what is a prototype's parameter list | `k3db.py keys TProtoPar` then `k3db.py sql "SELECT * FROM TProtoPar WHERE ProtoID = 138 ORDER BY CategoryID, ParSort"` |
| what does an integer parameter value mean | `k3db.py sql "SELECT TValue FROM TProtoSubst WHERE ParType = 49 AND Value = 1"` (direction of grain: «Вдоль D») |
| how an element form is described | `k3db.py sql "SELECT p.Ident, v.SValue, v.IValue, v.DValue FROM NGoodsPropValues v JOIN NProperties p ON p.ID = v.PropertyID WHERE v.EntityID = 2441"` |

The `--tsv <file>` form writes the answer as tab-separated text for `column -t` or `grep`, which is
how the 219-row property list was read rather than scrolled.
