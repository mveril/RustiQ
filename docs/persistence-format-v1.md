# RustiQ logical persistence format V1

This document specifies the storage-independent logical format used by RustiQ
scientific persistence, including the portable `.rustiq` ZIP/ZIP64 container.

## Active AO ERI cache

The active deterministic-integral cache is directory-backed and disabled by
default. A calculation opts into reuse explicitly in its runfile:

```toml
[cache]
enabled = true
```

Cache activation is part of the calculation configuration, while the cache root
is a machine-local application choice. The scientific core never chooses a user
or system cache directory. When caching is enabled, the RustiQ CLI uses
`dirs::cache_dir()/RustiQ` by default, `RUSTIQ_CACHE_HOME` when set, or
`rustiq run --cache-dir DIR` for a one-execution location override.
`--cache-dir` does not enable caching by itself. An AO ERI entry has this
layout:

```text
<cache-root>/eri/<scientific-identity-digest>/
├── manifest.json
└── arrays/integrals/ao-eri.npy
```

The cache validates the manifest version, scientific identity, artifact
representation, typed AO ERI attributes, payload size, SHA-256 digest and NPY
header before reading NPY data. AO ERI attributes include the basis-function
count and the current AO ERI computation version. `rustiq cache list` reports entries as `verified` only after the
payload has been checked for the expected byte size, SHA-256 digest, supported
f64 dtype and endianness, one-dimensional rank, and expected value count. These
checks use bounded memory; listing does not construct or load the ERI values.
Any missing, malformed, stale, truncated or corrupted entry is a cache miss and
must be recomputed; it is never used as scientific input. Entries are written
to a sibling temporary directory, finalized and synced, then atomically renamed
into place. Published entries are immutable, so concurrent producers can safely
leave the first completed entry in place.

Use `rustiq cache list` to inspect published entries in a table with `NAME`,
`FINGERPRINT`, `SIZE` and `STATUS` columns. Sizes are human-readable (`unknown`
when unavailable), and statuses are `verified` or `invalid`. An empty cache
prints `No cache entries found.`

Entries receive persistent English aliases such as `calm-xenon`, generated
with `petname`. Nouns combine scientific terms with lowercase forms of all 118
element names from `mendeleev`. The core crate's `build.rs` generates the combined
constant vocabulary using `Element::list()` and converts element names to
lowercase during the build. Existing names remain unchanged when
the vocabulary changes. Names are management metadata, not part of scientific
identity, the manifest, or NPY:

```text
<cache-root>/
├── eri/<fingerprint>/manifest.json
└── names/calm-xenon -> ../eri/<fingerprint>
```

Unix uses relative symbolic links. Other platforms, or filesystems without
symlink support, use a text file containing the full lowercase fingerprint and
a newline. Readers accept both representations and validate link targets without
following them. Names are atomically reserved without overwriting existing aliases;
collisions try another two-word name, up to 256 attempts. Failure to assign an
alias never invalidates a calculation or its cached integrals.

During `rustiq run`, successful cache publication is reported as
`AO ERI cache: stored as <name>` and reuse is reported as
`AO ERI cache: hit <name>`. If alias metadata cannot be created or read, RustiQ
reports the full 64-character fingerprint instead. Aliases are management-only
metadata and are not part of the scientific result or cache identity.

Names are assigned after publication and, for older entries, by `cache list`.
Listing therefore may create management metadata. Read-only caches remain
inspectable, with `-` for entries without an alias. The core `entries()` API is
read-only; `assign_missing_names()` performs assignment separately. Concurrent
writers may leave several aliases for one fingerprint; all work, and listing
uses the lexicographically first one.

Delete one entry with `rustiq cache remove calm-xenon` or
`rustiq cache remove <fingerprint>`. Fingerprints must contain exactly 64 lowercase
hexadecimal characters. Alias resolution does not read or hash NPY data.
Successful removal also deletes associated aliases. `rustiq cache remove --all`
removes published AO ERI entries and recognized orphan aliases without inspecting
payloads. Orphan aliases are not silently reassigned; malformed metadata is left
untouched. Names and fingerprints are validated rather than interpreted as paths.

## Logical entries

The core Rust API exposes `persistence::RustiQData` as a typed scientific
facade. Physical storage selection is an internal persistence concern: the
directory-backed ERI cache resolves folder storage internally, and the
portable `.rustiq` API resolves ZIP/ZIP64 internally rather than exposing a
generic storage backend. Internal readers load the bounded manifest first and
open scientific artifacts on demand. `read_eri` validates and decodes the AO ERI
NPY on every access, hashing the same buffered stream while decoding, and returns
an owned `CompactEri`; decoded values are not retained by `RustiQData`. Reads accept an immutable reference, with ZIP cursor
access synchronized internally.
Unknown representations can be copied internally as verified byte streams without
being decoded.

`set` borrows, validates and immediately serializes the value into a
`tempfile::TempDir`. Temporary payloads are indexed by artifact name.
It retains no decoded value and can fail on temporary-storage I/O errors. A
replacement becomes active only after its payload is written successfully; an
error leaves the previous artifact available. Temporary storage is removed when
replaced or when its last owner is dropped. Cloning `RustiQData` copies metadata
and provenance but shares the source and staged disk payloads. Replacing an
artifact in one clone leaves the others unchanged. Publication copies staged and
unchanged source payloads as verified streams with bounded buffers, without
decoding them. The original source archive is never changed by `set`.

The public scientific API is typed: `set_eri` and `read_eri` operate on
`CompactEri`. The generic `get::<AoEriArtifact>()` returns
`Result<Option<CompactEri>, ArtifactError>`, while
`set::<AoEriArtifact>(&value)` accepts only `&CompactEri`; only declared artifact
marker types are accepted. Artifact access reports `ArtifactError`, while NPY
format failures are represented by `NpyError`; storage, manifest, and persistence
orchestration errors remain internal. A future known artifact gets its own marker,
typed metadata, and accessors in `RustiQData`. NPY parsing and conversion remain
internal persistence details. Compact ERIs are decoded only with the
basis-function count from their typed manifest attributes; the NPY length is never
used to infer that scientific context. Matrix readers accept C and Fortran order
and matrix writers emit Fortran order.

For the directory cache:

- `manifest.json` is UTF-8 JSON and describes the format, producer, scientific
  identity and artifacts.
- `arrays/integrals/ao-eri.npy` is the AO electron-repulsion integral artifact.

Artifact paths are portable relative UTF-8 paths with `/` as the only separator,
independent of the host operating system. Empty components, `.`, `..`,
backslashes, drive-like prefixes containing `:`, absolute paths, Windows-reserved
device names, Windows-invalid filename characters, trailing dots/spaces, and paths
conflicting with `manifest.json` are rejected before storage access. Logical paths
are also checked case-insensitively to avoid cross-platform collisions.

Every artifact records common envelope metadata:

- logical path;
- byte size;
- representation identifier;
- content digest in the form `sha256:<lowercase hex>`;
- a representation-specific `attributes` object.

The common artifact envelope deliberately does not contain AO-ERI-specific fields.
Known representations decode their `attributes` into strict typed metadata.
Malformed attributes for a known representation are rejected rather than treated
as an unknown representation. Truly unknown representations preserve their raw
JSON attributes so newer manifests remain inspectable by older readers.
Preserving unknown metadata does not make an unsupported scientific
representation usable: consumers must reject artifacts they do not understand
when those artifacts are required for a calculation.

For `rustiq-compact-eri-v1`, the attributes are:

```json
{
  "basis_functions": 114,
  "computation_version": 1
}
```

NPY-specific metadata such as dtype, endianness and shape remains authoritative
in the NPY header rather than being duplicated in the manifest. Readers validate
the representation-specific semantic attributes together with the actual NPY
metadata, declared size and digest before scientific use. Payload integrity is
independent of its container.

## Generic artifact manifest

The cache root manifest, or each portable calculation entry, indexes scientific artifacts rather than a
union of every scientific state RustiQ may ever persist. A representative entry
has this shape:

```json
{
  "path": "arrays/integrals/ao-eri.npy",
  "size": 123456,
  "representation": "rustiq-compact-eri-v1",
  "digest": "sha256:...",
  "attributes": {
    "basis_functions": 114,
    "computation_version": 1
  }
}
```

The `representation` field selects the semantic contract for both the payload
and its attributes. RustiQ readers use typed attributes for known
representations and retain unknown attributes unchanged for forward-compatible
inspection. Future matrix, SCF restart, converged-HF, and post-HF representations
can therefore define their own attributes without changing the common artifact
envelope.

## `rustiq-compact-eri-v1`

AO ERIs are a one-dimensional NPY array of IEEE-754 binary64 values. Object and
pickled arrays are forbidden. Readers must validate the declared byte size,
dtype, rank, element count and digest before scientific use. Both little- and big-endian binary64 NPY
payloads are readable; writers use the native binary64 dtype emitted by `npyz`,
and the dtype stored in the NPY header defines the payload endianness.

For `n` basis functions, define the symmetric pair index

```text
pair(i, j) = a(a + 1)/2 + b, where a = max(i, j), b = min(i, j).
```

Then define

```text
eri(mu, nu, lambda, sigma) = pair(p, q),
p = pair(mu, nu), q = pair(lambda, sigma).
```

The NPY value at that final index stores `(mu nu | lambda sigma)`. Its length is
`m(m + 1)/2`, where `m = n(n + 1)/2`. This is the stable ordering implemented by
`PairIndex` and `EriIndex`; the NPY shape alone never defines these semantics.

## `scientific-identity-v1`

The identity is SHA-256 over an explicit canonical byte stream, not serialized
Rust structs or JSON. Collections and strings are prefixed by unsigned 64-bit
big-endian lengths; integers are big-endian; floating-point values are their
IEEE-754 binary64 bits in big-endian order, with negative zero normalized to
positive zero.

The stream contains, in order:

1. identity identifier, AO ERI computation version, and ERI representation identifier;
2. ordered atoms: atomic number and coordinates in Bohr;
3. ordered effective AO data consumed by the ERI engine: shell center,
   normalized component angular momentum, primitive exponents and effective
   normalized coefficients;
4. Schwarz screening state, encoded distinctly as disabled or enabled with a
   positive finite threshold.

Producer version, paths, timestamps, compression and container metadata do not
participate in scientific identity.

The AO ERI computation has its own explicit version, independent of the
persistence identity version, NPY representation, and RustiQ package version.
It is included in the canonical scientific-identity digest and is also stored
as the AO ERI artifact attribute `attributes.computation_version`. Bumping that
version changes the fingerprint and causes older ERI artifacts to be reported as
`invalid`, even when their inputs and storage representation are otherwise
unchanged.

A portable experimental stored ERI artifact can carry computation version
`2147483649` for `integral` 0.4.3 with RustiQ stored adapter v1. Its binary
payload uses the same canonical compact ordering. The calculation snapshot
retains the native input fingerprint and the artifact attribute records how
the values were produced. Readers can inspect or decode this payload, and
scientific reuse and the disposable AO ERI cache require the qualified native
computation version.

## Portable `.rustiq` V1

### Relationship to EZFIO

A `.rustiq` bundle adapts the idea of keeping calculation inputs and reusable
scientific data together in a structured, inspectable store from
[EZFIO](https://gitlab.com/scemama/EZFIO), the data format used by
[Quantum Package 2 (`qp2`)](https://github.com/QuantumPackage/qp2).
`.rustiq` is an independent RustiQ format: it is not an EZFIO implementation,
does not use its directory layout or APIs, and is not binary-compatible with
EZFIO.

| Aspect          | EZFIO in Quantum Package                                                                                                                | RustiQ `.rustiq`                                                                                                                                                                                                                                                                                                                                                       |
| --------------- | --------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Main role       | Working database for Quantum Package calculation inputs and data generated or consumed across its methods.                              | Portable snapshot of one or more RustiQ calculations, used to inspect scientific state and reuse compatible artifacts.                                                                                                                                                                                                                                                 |
| Storage         | Hierarchical directory whose filesystem layout organizes the data; the Quantum Package guide describes its entries as plain-text files. | One ZIP/ZIP64 archive with a versioned manifest, request and resolved snapshots, optional source files, and per-calculation artifacts.                                                                                                                                                                                                                                 |
| Access          | EZFIO generates data access APIs used by Quantum Package, with documented Fortran, Python, OCaml, and Bash interfaces.                  | RustiQ's typed Rust persistence APIs and CLI commands read, write, reuse, and inspect the archive.                                                                                                                                                                                                                                                                     |
| Data scope      | Broad Quantum Package data, including molecular input and state created during its workflows, such as molecular orbitals.               | RustiQ scientific snapshots and currently supported atomic-orbital electron-repulsion integral (AO ERI) data; HF orbitals, SCF restart state, DIIS history, and MP2 results are not persisted.                                                                                                                                                                         |
| Update model    | Quantum Package methods use the EZFIO database as their shared calculation state.                                                       | Reuse opens the source bundle read-only. RustiQ publishes one new snapshot after every requested calculation has produced a result; preparation or execution errors prevent publication, while HF-only non-convergence can still publish AO ERIs. Replacing the source requires explicitly selecting the same resolved destination as both `--reuse` and `--artifact`. |
| Reuse selection | Programs read and update the selected EZFIO database through its generated APIs; later methods can reuse stored molecular orbitals.     | RustiQ checks per-artifact scientific compatibility, then can fall back to its enabled local AO ERI cache or recomputation.                                                                                                                                                                                                                                            |

The EZFIO characteristics above follow the Quantum Package
[quick-start guide](https://quantum-package.readthedocs.io/en/master/users_guide/quickstart.html)
and its [EZFIO programmer guide](https://quantum-package.readthedocs.io/en/master/programmers_guide/ezfio.html).

A portable artifact is a ZIP archive with ZIP64 support, containing a non-empty
collection of independently reusable calculations. Single-calculation archives
use the same V1 format with exactly one entry. The normative root schema is
[`portable-manifest-v1.schema.json`](../schemas/portable-manifest-v1.schema.json).
A [golden H2 manifest](../crates/rustiq-core/tests/data/persistence/portable-manifest-h2-v1.json)
records the ordinary single-calculation case.
The directory cache retains its existing single-artifact manifest and layout.

```text
manifest.json
sources/0                                  optional shared opaque provenance
calculations/calculation-0/request.json     normalized requested state
calculations/calculation-0/calculation.json resolved scientific state
calculations/calculation-0/arrays/integrals/ao-eri.npy
calculations/calculation-1/request.json
calculations/calculation-1/calculation.json
...
```

The root contains `format: "rustiq-persistence"`, `format_version: 1`,
`kind: "portable"`, `producer`, optional `sources`, and `calculations`.
Each calculation entry contains `id`, `scientific_identity`, `request`,
`calculation`, and `artifacts`. There is no root scientific identity or artifact
map. Compatibility remains specific to each calculation and artifact.

Writers assign deterministic identifiers `calculation-0`, `calculation-1`, ...
in collection order. Readers accept unique `calculation-<digits>` identifiers.
Identifiers are references within a snapshot, not scientific identities; neither
identifiers, source order nor user labels enter scientific compatibility.
Request/resolved references and artifacts must stay inside their entry's
`calculations/<id>/` namespace. References are full archive member paths:

```json
"request": {
  "path": "calculations/calculation-0/request.json",
  "version": 1,
  "size": 1234,
  "digest": "sha256:..."
},
"calculation": {
  "path": "calculations/calculation-0/calculation.json",
  "version": 1,
  "size": 1234,
  "digest": "sha256:..."
}
```

`size` and `digest` describe exact uncompressed bytes, including whitespace.
Each snapshot has an independently versioned schema. Producer version is
provenance, not an invalidation rule. An entry may contain no numerical artifacts.
A bundle represents the supplied calculation collection, not an append-only history.
Shared sources are stored once; numerical payload deduplication is not implemented.
The pre-release single-calculation portable layout is replaced by this V1 contract;
there is no migration reader for that unpublished layout.

### Normalized request and optional source provenance

The normalized request has its own version, independent of the V1 bundle,
the resolved calculation, and numerical artifacts:
[`request-snapshot-v1.schema.json`](../schemas/request-snapshot-v1.schema.json)
and [`request-snapshot-v2.schema.json`](../schemas/request-snapshot-v2.schema.json).
See the [H2 golden V1 request](../crates/rustiq-core/tests/data/persistence/request-h2-v1.json).
`request.json` is constructed from `PreparedCalculation::request()`, not source
TOML/XYZ or the resolved snapshot. It uses `format: "rustiq-request"`; its
`version` must match the request reference in the manifest. Reopening
reconstructs a typed `CalculationRequest` without original input files.

Writers use request V2 for a non-default integral strategy, an explicit AO ERI
budget, or a percentage MP2 budget. Otherwise they continue to write request V1.
Current readers open existing V1 requests, including development snapshots
with the integral strategy or fixed AO ERI budget fields, but a percentage
requires request V2. A reader that supports only V1 rejects the V2 request
reference when opening the bundle, even if the numerical payloads are unchanged.
Conventional calculations use the V1 resolved calculation reference; density
fitting uses `calculation-snapshot-v2.schema.json` and the V2 resolved
calculation reference. Source references remain V1. A fitting request uses
both `eri_representation: "density-fitting"` and a nonblank
`eri_auxiliary_basis`; its strategy, when present, is `auto` or `stored`.

The V2 resolved calculation record adds the required `density_fitting` object
after `ao_eri_computation_version`. It records version 1, the relative metric
cutoff `1e-10`, the auxiliary basis label, and the orbital and auxiliary shell
arrays. Each shell records its center, angular momentum, `pure` flag, primitive
exponents, and contraction coefficients. The stored orbital shells retain the
grouping needed to reconstruct the integral engine representation; the
effective normalized AO components in `basis` remain the orbital identity.
The fitting factors and conventional AO ERIs are not stored in a DF bundle.

The request preserves ordered atoms in the requested `bohr`/`angstrom` units,
charge, multiplicity, a portable basis label, requested `auto`/`rhf`/`uhf`/`rohf` method,
defaulted HF settings, and optional MP2 settings. The requested history size
`diis_size` is required and remains present even when DIIS is disabled.
`diis` and `diis_size` are independent requested values. The requested MP2 memory limit is tagged
`{"kind":"auto"}`, `{"kind":"fixed","bytes":...}`, or
`{"kind":"percentage","percent":75}`. The percentage is an integer from 1
through 100. RustiQ resolves memory budgets during execution. If the request
leaves the random seed unspecified, preparation chooses a fresh seed. The unresolved request
keeps that state while `calculation.json` records the concrete seed actually used.
Comments, source
spans, source paths, cache configuration, and output/UI settings are excluded.
The wire fields remain independent of Rust struct organization: integral screening
is encoded as `hf.eri_schwarz_threshold`, orthogonalization as
`hf.linear_dependency_threshold`, and DIIS as `hf.diis` / `hf.diis_size`.
The optional `hf.eri_strategy` records a non-default requested integral strategy
(`"stored"` or `"direct"`). The default is `"auto"`. An explicit AO ERI
payload budget is encoded in the optional `hf.eri_memory_limit` object using
the same fixed or percentage representation as MP2. Its absence means
automatic selection, including in older V1 snapshots.
The decoder maps these to `IntegralConfig`, `OrthogonalizationConfig`, and
`DiisConfig`, respectively.
The basis label is informational; resolved AO contents define scientific identity.

Sources are optional opaque bytes, including non-UTF-8 content. They are never
parsed to reconstruct either semantic snapshot and never enter compatibility.
The optional manifest `sources` array contains records such as:

```json
{
  "original_name": "../input.toml",
  "path": "sources/0",
  "version": 1,
  "size": 123,
  "digest": "sha256:..."
}
```

`original_name` is informational provenance and may contain an original path.
It is never used as an extraction or publication path. Writers assign safe member
names (`sources/0`, `sources/1`, ...); readers accept safe relative members under
`sources/` and reject duplicate references. Sources have size/SHA-256 checks and
are read eagerly with a combined 64 MiB limit, at most 256 sources, and at most
4096 UTF-8 bytes per original name. Missing sources are valid for direct Rust API
use. `request.json` and `calculation.json` are required independently of sources.

The reader validates request semantics and their consistency with the resolved
molecule, method, scientific settings, and MP2 selection. Requested Angstrom
coordinates are checked using the V1 constant `0.529177210903` Angstrom per
Bohr, rounded to binary64, and binary64 division. A resolved coordinate may differ
from that result by at most four adjacent binary64 values (ULPs), allowing final
rounding differences between independent implementations. This includes at most
four subnormal steps near zero; there is no absolute chemistry-level tolerance.
Both values and the converted result must be finite. Bohr requests compare
numerically exactly, treating signed zeros as equal. This V1 rule is independent
of domain conversion constants or dependency updates. `calculation.json` remains
authoritative for resolved coordinates and scientific identity; validation never
replaces or rounds them. HF method resolution is also frozen by V1 rather than
delegated to the current RustiQ domain policy: `auto` resolves to RHF for a
closed-shell singlet (multiplicity 1 with an even electron count) and to UHF
otherwise; explicit RHF is valid only for a closed-shell singlet, while explicit
UHF or ROHF retains the requested reference. ROHF uses high-spin integer occupations. A missing requested random seed may resolve to a generated seed.
Neither snapshot substitutes for the other.

### Resolved scientific snapshot

The normative structural schema is
[`calculation-snapshot-v1.schema.json`](../schemas/calculation-snapshot-v1.schema.json).
The [H2 golden snapshot](../crates/rustiq-core/tests/data/persistence/calculation-h2-v1.json)
provides a complete example. Wire records are explicitly defined, independently
of domain Rust struct layouts and package versions. Iteration limits, DIIS sizes,
and frozen-orbital counts use unsigned 64-bit JSON integers (maximum
18446744073709551615). Domain conversions are checked in both directions;
a reader rejects values exceeding its host integer range.

- `format: "rustiq-calculation"`, `version: 1`, `units: "bohr"` identify the
  snapshot contract and coordinate unit.
- `atoms` contains ordered atomic numbers and positions; `charge` and
  `multiplicity` define the molecular electronic state.
- `basis` contains effective AOs in integral-engine order. Each has a center,
  ordered Cartesian components with three angular-momentum integers, and ordered
  primitives with positive exponents and effective normalized coefficients.
  These include any spherical-component weights already applied by the engine.
  Consumers must not normalize them again. A basis name or source file is not
  needed to interpret the stored AO representation.
- `hf` contains the resolved `rhf`/`uhf`/`rohf` method, iteration limit, convergence and
  linear-dependency thresholds, Schwarz threshold, DIIS history size, and density
  guess. `null`/omitted Schwarz threshold means screening disabled;
  `null`/omitted DIIS size means DIIS disabled.
- Density guesses are tagged as `core_hamiltonian`, `one_electron`, `random`, or
  `zero`. Perturbations and random guesses record distribution parameters and a
  required concrete resolved seed. A missing or null seed is invalid in
  `calculation.json`. Seeds chosen during preparation are captured here, while an
  initially unspecified seed stays unspecified in `request.json`. This does not capture
  generator state or promise exact SCF continuation.
- `mp2` is absent/null for HF-only requests, or contains `frozen_orbitals`.
  This records the request, not an MP2 result or proof of convergence.
- `ao_eri_computation_version` states the scientific algorithm identity used for
  AO ERIs; the snapshot independently reproduces `scientific-identity-v1`.

Coordinates and all floating parameters must be finite. Exponents and positive
thresholds must be greater than zero. Electron counts, multiplicity and RHF method
must be mutually consistent. Random uniform bounds must be finite, ordered, and
have a finite width; normal standard deviation must be positive. Arrays must be
nonempty where the schema requires them. Cross-field scientific checks supplement
the structural JSON schema. Unsupported snapshot versions and unknown fields in
known snapshot records are errors.

The snapshot excludes cache locations, source paths/spans, output presentation,
and memory budgets. Floating-point JSON parsing preserves binary64 round trips,
so reparsing a snapshot cannot change its canonical scientific identity.
The resolved snapshot supports reconstructing a prepared calculation through
`RustiQData::prepare_calculation` and rerunning it through `rustiq run FILE.rustiq`.
These are fresh HF/MP2 executions that reuse compatible stored AO ERIs when
present and compute them otherwise. Optional HF artifacts persist converged
orbitals through the Rust API, but execution does not yet consume them. Partial
SCF state and DIIS history are not persisted for restart.

### Rust API

`RustiQBundle::new(Vec<RustiQData>)` validates a non-empty portable collection.
`calculations()` and `calculations_mut()` expose entries in manifest order, with
independent typed artifact access and compatibility. The mutable slice cannot
change cardinality. `add_source` / `sources` manage shared provenance; construction
also lifts and deduplicates identical source name/byte pairs attached to entries.
`RustiQBundle::open` reads all request/resolved snapshots but leaves arrays lazy.
`write` publishes all supplied entries as one complete snapshot.

```rust,ignore
use rustiq_core::persistence::{RustiQBundle, RustiQData};

let entries = prepared_calculations.iter()
    .map(RustiQData::from_calculation)
    .collect::<Result<Vec<_>, _>>()?;
let mut bundle = RustiQBundle::new(entries)?;
bundle.add_source("batch.ncl", original_source_bytes)?;
bundle.write("batch.rustiq")?;
let reopened = RustiQBundle::open("batch.rustiq")?;
for entry in reopened.calculations() {
    println!("{:?}", entry.calculation().expect("portable context").hf_method());
}
```

The existing single-calculation `RustiQData::open/write` methods delegate to the
same bundle implementation. `open` rejects multi-calculation archives explicitly,
so callers cannot silently drop entries. Sources returned by `RustiQData::open`
are the single bundle's shared provenance. Bundle entries use `bundle.sources()`.

`RustiQData::from_calculation(&PreparedCalculation)` captures requested and resolved inputs
without executing HF. `set_eri` / `set::<AoEriArtifact>` borrow a
`CompactEri` whose dimension matches those inputs. The caller is responsible for
supplying the ERIs computed for that calculation, rather than unrelated values
of the same shape.

```rust,ignore
use rustiq_core::persistence::{CompactEri, RustiQData};

// `prepared` is produced by CalculationBuilder; `eri` belongs to these inputs.
let mut data = RustiQData::from_calculation(&prepared)?;
// Optional: preserve exact source bytes separately from scientific state.
data.add_source("calculation.toml", original_toml_bytes)?;
data.set_eri(&eri)?;
data.write("water.rustiq")?;

let restored = RustiQData::open("water.rustiq")?;
let context = restored.calculation().expect("portable context");
println!("{:?}: {} AOs", context.hf_method(), context.basis().len());
for (name, representation) in restored.artifact_representations() {
    println!("{name}: {representation}");
}
if restored.eri_is_compatible(&prepared) {
    let eri: CompactEri = restored.read_eri()?;
}
```

`request()` exposes the reconstructed typed normalized request. `sources()`
exposes exact captured bytes and informational original names. `calculation()`
exposes read-only typed resolved context, including atoms, effective basis,
HF settings and MP2 request. `producer()` exposes provenance, and
`artifact_representations()` lists known and unknown artifacts without loading
arrays. These inspections do not certify payload integrity.

`open` requires only read access to the source. It validates the container index,
manifest, both snapshot versions/digests/schemas, source sizes/digests, scientific
identity, and declared artifact sizes. ERI dimensions and computation-version
metadata must agree with the snapshot. It does not decode numerical arrays.
The first typed read verifies SHA-256, bounded NPY header, f64 dtype, shape and
exact payload length before decoding. Further reads return the same object.
Missing ERIs are represented by `get::<AoEriArtifact>() == Ok(None)`; an
unsupported representation is never silently treated as usable scientific data.

`eri_is_compatible` compares effective integral inputs with another prepared
calculation without loading arrays. Changing an HF-only request to MP2 does not
invalidate AO ERIs. Compatibility does not imply that the payload has already
been verified. The CLI exposes bundle selection and publication through the
`run --reuse`, `run --artifact`, and `artifact inspect` commands described
below.

Every new archive written by RustiQ records producer name `RustiQ` and the
current package version, including when rewriting an older or foreign archive.
Producer provenance does not change scientific identity.

Writing a reopened archive preserves both semantic snapshots and exact captured
source bytes. It preserves unloaded artifacts by verified streaming
copy, including unknown representations and their attributes. Known ERI headers
are checked before preservation; overwritten ERIs use the current representation.
Errors use `PortableError` (including `AlreadyExists`, unsupported version,
invalid context/archive, I/O and artifact errors), without public ZIP types.

### Publication and container policy

Writing creates a sibling temporary file, writes snapshot and artifacts with
SHA-256 metadata, writes the manifest, finalizes the ZIP, syncs the file, and
reopens it to validate the final index/context. Publication uses an atomic
no-clobber operation. **An existing destination is never replaced**, including
when two producers race to create it. Unix additionally syncs the parent
directory after publication. Failures before publication leave the destination
untouched and clean up the temporary file. A directory-sync error after
publication can leave a complete output file and is still reported as an error.

Writers use `Stored` for numerical/opaque artifacts and `Deflated` for
JSON members (`manifest.json`, `request.json`, and `calculation.json`). Streaming
payloads reserve ZIP64 local-header fields even for small arrays, allowing growth
past 4 GiB without buffering. ZIP64 central/end
records are emitted when required. Timestamps are fixed to 1980-01-01 00:00:00,
permissions to regular files with mode 0644, and member order is deterministic.
Repeated writes of the same data by the same implementation produce identical
bytes; compression-library changes are not promised byte-identical output and
never change scientific identity.

### Defensive reading limits

Portable V1 accepts only single-disk ZIP archives with regular file members;
directory entries are unnecessary and rejected. Supported compression is Stored
or Deflated. Encryption, links, devices and other special entry types are errors.
The reader validates original central-directory records before the ZIP library
indexes them, so duplicate names cannot be silently collapsed.

Limits applied before parsing or allocating payloads:

| Structure                                          |  Limit |
| -------------------------------------------------- | -----: |
| Uncompressed manifest                              |  1 MiB |
| Uncompressed request snapshot, per calculation     | 64 MiB |
| Uncompressed calculation snapshot, per calculation | 64 MiB |
| Combined shared sources                            | 64 MiB |
| Members                                            |  4,096 |
| Central directory                                  | 16 MiB |
| ZIP64 end-record body                              | 64 KiB |
| NPY header body                                    | 64 KiB |

All member paths obey the logical path rules above. File/ancestor conflicts and
case-insensitive collisions are rejected; metadata paths are reserved. Names must
be valid UTF-8; non-ASCII names require the ZIP UTF-8 flag. Alternative Unicode
path extra fields and duplicate extra fields are rejected to avoid competing
names. Local/central names, flags and compression must agree. Invalid offsets,
overlapping payloads, truncated directory records, and inconsistent ZIP64 fields
are rejected. ZIP metadata names are not extracted onto the filesystem.

Actual decompressed length and ZIP CRC are checked, in addition to independent
SHA-256 digests. Streamed members cannot exceed their declared uncompressed size.
NPY object/pickle arrays, unsupported dtype/rank, dimension overflow, extra bytes,
and incomplete arrays are rejected. Large legitimate ERIs still require memory
for the decoded `CompactEri`; there is no artificial 4 GiB payload limit.

### Interoperability fixtures

`tools/reference/generate_portable_fixtures.py` regenerates Python-produced
ZIP64 fixtures using only standard-library modules and the existing NumPy byte
fixtures. Single- and multi-calculation bundles, shared sources, and both little- and
big-endian f64 payloads are covered. The Python tests
independently reproduce the scientific identity and verify ZIP/JSON/NumPy output
written by Rust. Rust tests also exercise a sparse archive with offsets beyond
4 GiB without allocating a multi-gigabyte payload.

Run `uv run --locked pytest tools/reference` for interoperability and scientific
reference comparisons, separately from the Cargo suite.

## Single-calculation execution APIs

Portable V1 can contain multiple calculations. The current convenience execution
API operates on one calculation, so `RustiQData` represents exactly one entry and
`RustiQData::open` rejects multi-calculation archives. Newly written single-entry
archives use `calculation-0` within the normal V1 bundle layout. Callers should
neither depend on nor manipulate the numeric index.

```rust
// Calculation -> .rustiq
let prepared = CalculationBuilder::new(&geometry, &basis_file).prepare()?;
let hf = prepared.run_hf()?;
let mut data = RustiQData::from_calculation(&prepared)?;
data.write_with_eri("water.rustiq", hf.ao_eri().ok_or(ArtifactError::Missing)?)?;
```

For one publication, prefer `write_with_artifacts`: it streams a slice of typed
borrowed values into the archive without temporary staging or payload cloning.
`write_with_eri` is a convenience wrapper for a single borrowed AO ERI. The general
API accepts one value per logical artifact name; duplicate names are rejected
before writing. Supplied values replace matching source entries in the output
only, while the remaining artifacts are copied as verified streams. The source
data and caller-owned values remain unchanged.

```rust,ignore
use rustiq_core::persistence::{AoEriArtifact, ArtifactError, ArtifactRef};

let artifacts = [ArtifactRef::new::<AoEriArtifact>(hf.ao_eri().ok_or(ArtifactError::Missing)?)];
data.write_with_artifacts("water.rustiq", &artifacts)?;
```

Currently the only known artifact marker is `AoEriArtifact`. As additional markers
are implemented, their borrowed values can be included in the same slice without
adding a publication method for each combination of artifact types. This API
publishes one calculation; `RustiQBundle` remains the collection API.

Use `set_eri` or `set` to stage artifacts before a later publication. These setters
borrow their values too, but require temporary space and a subsequent read during
publication. They remain useful when collecting or replacing artifacts over time.

```rust
// .rustiq -> Calculation
let data = RustiQData::open("water.rustiq")?;
let prepared = data.prepare_calculation()?;
let result = prepared.execute()?;
let eri = result.hf.ao_eri();
```

`prepare_calculation` consumes the data facade and restores the resolved molecule,
AO basis, and scientific options. It retains the archive as a read-only artifact
source. Payloads are decoded lazily when execution needs them. Compatible AO ERIs
are verified and reused automatically by `execute`, `execute_with_context`, and
`run_hf`; missing or incompatible artifacts fall back to the enabled local cache
and then computation. Corrupt or unsupported compatible payloads fail explicitly.
The source archive is never modified.

A new calculation can also reuse a previous archive with different requested options:

```rust
let prepared = CalculationBuilder::new(&geometry, &basis_file)
    .with_mp2(Mp2Config::default())
    .prepare()?
    .with_reuse_data(RustiQData::open("water-hf.rustiq")?)?;
let result = prepared.execute()?;
```

The execution interface is independent of the input source. An internal enum
distinguishes configuration-only execution from portable artifact reuse. The
resolver uses the existing sealed `Artifact` markers for presence, compatibility,
and loading, rather than archive paths or a public storage/backend trait. Future
HF solution and restart markers can participate at their respective stages through
the same resolver; those representations are not implemented yet.

`CalculationEvent::ArtifactReuse` reports per-artifact reused, missing, or
incompatible decisions. Its decision type also distinguishes intentionally ignored
state for future selection policies. Execution reads compatible artifacts directly
from the source without copying them to temporary storage. It never stages newly
computed artifacts implicitly: repeated executions use the explicitly enabled
local ERI cache or recompute missing values. Temporary staging belongs only to
explicit `set` calls. An I/O error while publishing requested output can still
fail publication, but HF execution does not depend on implicit temporary staging.
The explicitly enabled ERI disk cache retains its own I/O policy.
Compact ERI clones within an execution share immutable storage; mutation detaches
that storage. The source snapshot is never rewritten by execution.

For callers managing portable data explicitly, `take_compatible_eri` checks
scientific compatibility before returning the tensor. It takes `&self`, as do
`get`, `read_eri`, and `RustiQBundle::select_ao_eri`; inspecting or selecting
artifacts does not require mutable data or mutable bundle entries. The lower-level
`execute_with_eri` and `run_hf_with_eri` APIs accept a caller-supplied
`CompactEri` and validate its expected element count, but cannot establish that
the tensor came from matching geometry, AO ordering, or screening settings. The
caller owns that provenance check. ERIs remain accessible in the HF solution
and are reused by MP2.

A complete H2/STO-3G example set is in
[`crates/rustiq-core/examples`](../crates/rustiq-core/examples). Each file shows
one workflow. `calculate_from_rustiq` uses only the archive; the other examples
load geometry and basis from repository sample and test data:

```sh
cargo run -p rustiq-chem-core --example hf_calculation
cargo run -p rustiq-chem-core --example write_rustiq
cargo run -p rustiq-chem-core --example read_rustiq
cargo run -p rustiq-chem-core --example calculate_from_rustiq
cargo run -p rustiq-chem-core --example copy_rustiq
```

The examples read and write archives in the ignored
`crates/rustiq-core/examples/data/` directory. The read examples expect
`h2.rustiq` to have been created by `write_rustiq`.

## CLI publication and bundle selection

`run --artifact PATH` writes the current non-empty calculation collection using
this V1 format. TOML and single Nickel inputs produce one entry; Nickel batches
produce one entry per requested calculation. The CLI stores AO ERIs
for every result and a converged HF artifact when available, including the
HF reference of a successful MP2 calculation. Exact main-input and geometry bytes
are optional shared provenance, not scientific compatibility inputs. Imports are
not recursively captured.

`run --reuse PATH` opens the bundle read-only. `RustiQBundle::select_ao_eri`
selects the first compatible, supported AO ERI in manifest order for each effective
calculation, independently of labels or source order. Missing or incompatible
state falls through to an enabled local cache and then computation. A corrupt
selected payload is an explicit error. Selection can also return `Ignored` for
an internally disabled reuse policy, without decoding or deleting the artifact.
The CLI does not expose selection filters.

`RustiQBundle::write` publishes without overwriting. `RustiQBundle::replace`
writes, finalizes, syncs and validates a complete sibling temporary archive before
atomic replacement. The CLI uses replacement only when `--reuse` and `--artifact`
resolve to the same canonical destination; symbolic aliases preserve the
symlink and replace its target. Other existing destinations, including
different hard links, are rejected. Source archive handles are closed before
replacement. Failures
before publication leave the previous bytes intact.

The CLI publishes only after all requested calculations have produced results.
An HF-only calculation that reaches its iteration limit still returns a result
and can contribute its AO ERI. If MP2 was requested but HF does not converge,
execution fails and prevents publication. Any preparation or execution error
prevents publication of the whole collection. New snapshots contain only the
current requested collection and its compatible known artifacts, not a history
of the source bundle.

`artifact inspect` uses typed versioned snapshots without arbitrary extraction or
scientific execution. It lists unknown artifact representations too. Inspection
validates the archive index, provenance, request/resolved snapshots, scientific
identity, and declared artifact sizes. It does not hash or decode numeric
payloads; those checks are deferred until a calculation selects and reads a
payload. Requested cache and terminal settings are not reconstructed because
they are frontend policy, absent from the scientific snapshots. The CLI
reference documents commands and JSON presentation.


`RustiQData::check::<A>()` verifies a declared artifact without materializing
its numerical arrays. `RustiQBundle::check()` reports a result for each
declared artifact. It records unsupported representations and unknown names
without reading their payloads. `RustiQBundle::check_archive()` opens an
archive for verification and reports missing members and size mismatches
as individual failures for supported artifacts. The CLI exposes these
results through `artifact verify --format json` and its
[JSON schema](../schemas/artifact-verification-v1.schema.json).


## Converged HF artifact V1

A portable calculation entry may contain `converged_hf`, with representation
`rustiq-converged-hf-orbitals-v1` and entry-relative path `orbitals/converged-hf.json`.
Readers also accept the HF V2 representation described below.
The normal artifact manifest records its exact byte size and SHA-256 digest;
`attributes` is an empty object. This optional addition leaves the outer format
at V1. Existing archives with no HF artifact remain valid.

The UTF-8 JSON object has the following fields, with no unknown fields accepted:

| Field | V1 meaning |
| --- | --- |
| `version` | Integer `1`; other versions are rejected by typed access. |
| `identity` | Lowercase SHA-256 digest of the resolved HF context encoding below. |
| `basis_dimension`, `effective_rank` | Unsigned 64-bit AO row count and retained MO column count. |
| `iterations` | Unsigned 64-bit completed SCF iteration count, positive and within the context limit. |
| `electronic_energy`, `nuclear_repulsion_energy`, `total_energy` | Binary64 HF energies in Hartree. |
| `delta_energy`, `residual_norm` | Final absolute energy change in Hartree and SCF residual norm; nonnegative and strictly below the resolved convergence threshold. |
| `linear_dependency_threshold` | Exact overlap rank threshold from the context. |
| `spin` | RHF: null; UHF and ROHF: `[s_squared, ideal_s_squared, spin_contamination]`. |
| `orbitals` | Reference-specific channels described below. |

For RHF, `orbitals` is `{"reference":"rhf","shared":CHANNEL}`. For UHF it is
`{"reference":"uhf","alpha":CHANNEL,"beta":CHANNEL}`. ROHF uses
`{"reference":"rohf","shared":CHANNEL,"beta_occupied":N_BETA}`. A channel has exactly
`coefficients`, `energies`, and `occupied`. In the NPY representation, each
array field is an object with exactly `path`, `size`, and `digest`, using the
same byte-size and SHA-256 conventions as artifact manifest entries. Paths are
entry-relative and fixed by the layout below. Every leaf is size- and digest-checked
on typed access and when forwarding the artifact to a new bundle. NPY leaves have
no fixed byte-size ceiling. These references are covered by the HF JSON digest.

Coefficients are a binary64 NPY matrix with shape
`(basis_dimension, effective_rank)`, retaining original AO row order. Writers
use Fortran order; readers also support C order. Energies are a one-dimensional
binary64 NPY array of length `effective_rank`, in Hartree.

RHF and ROHF store `orbitals/coefficients.npy` and `orbitals/energies.npy`. UHF stores
`orbitals/coefficients/alpha.npy`, `orbitals/energies/alpha.npy`, and the matching
`beta.npy` files in those two directories. The metadata stays at `orbitals/converged-hf.json`.


`occupied` is an unsigned 64-bit prefix count: doubly occupied spatial orbitals
for RHF, singly occupied orbitals per spin for UHF. For ROHF, the shared
channel count is the alpha occupation; the first `beta_occupied` columns are
doubly occupied and the rest of the occupied prefix singly occupied.
ROHF is an additive method tag, not a change to the format or layout of
existing RHF/UHF records. Older readers unaware of ROHF must reject the new
tag instead of interpreting it as another method. Unknown reference layouts
are rejected. All numerical values must be finite. The rank must be positive,
no greater than the AO count, and large enough for each occupied channel.
Occupations must match the electron count derived from atomic numbers, charge,
and multiplicity: RHF has N/2 occupied orbitals, UHF and ROHF have
(N + multiplicity - 1)/2 alpha and (N - multiplicity + 1)/2 beta orbitals.

HF context identity V1 is separate from the manifest's AO ERI identity. It is
SHA-256 of the ASCII domain prefix `rustiq-converged-hf-context-v1` followed by
one zero byte and the compact JSON serialization of the explicit resolved
`calculation.json` V1 wire record, with `mp2` set to null. Serialization follows
wire declaration order: `format`, `version`, `units`, `atoms`, `charge`,
`multiplicity`, `basis`, `hf`, `mp2`, `ao_eri_computation_version`; nested records
follow their V1 declaration order. Binary64 values use serde_json's shortest
round-trip decimal representation (including signed zero). This identity
includes geometry, effective ordered AO components, charge, multiplicity,
resolved reference, screening, overlap threshold, convergence threshold,
iteration limit, DIIS settings, and the resolved guess including random seeds.
Producer, source paths, presentation, resource budgets, and downstream MP2
settings are excluded. It identifies compatible inputs, not a unique SCF
stationary point or a promise of bitwise reproducibility across platforms.

For a density-fitted context, the HF identity instead uses the prefix
`rustiq-converged-hf-context-v2` followed by a zero byte and the compact JSON
serialization of the V2 resolved calculation record with `mp2` set to null.
Its declaration order is the V1 order above followed by `density_fitting`;
the nested fitting object and shells use the field order described above.
Thus the identity includes the auxiliary basis and its fitting parameters.

Solutions produced by `PreparedCalculation` retain this identity through typed
and generic solution conversions. If their context cannot be represented by the
portable V1 contract, conversion to an HF artifact returns an error. The public
`ConvergedHf::from_solution` accepts only converged runtime HF solutions; it
copies orbital arrays and convergence metrics without cloning or retaining the
AO integral representation. Cloning the artifact shares its immutable backing.
Use `set::<ConvergedHfArtifact>(&value)` on a matching entry to validate and
stage the payload on disk. `get::<ConvergedHfArtifact>` returns an independently
owned value with a reference-specific `HfOrbitals` view. Entry clones share
stored payloads, and replacement affects only the modified entry.
`ArtifactRef::new::<ConvergedHfArtifact>(&value)` supports direct publication
without staging.
The runnable offline example is `crates/rustiq-core/examples/persist_hf.rs`.

Opening validates the entry context and declared payload size without decoding
HF. Every typed access checks representation, JSON payload size (maximum 256 MiB),
SHA-256, JSON version/layout, identity, dimensions, occupations, and convergence
metadata without retaining the decoded value in the entry. Borrowed values are
validated before publication. Forwarding stored HF artifacts streams their NPY
leaves and verifies paths, sizes, and SHA-256 without decoding orbital arrays;
semantic validation requires the typed getter. Existing AO ERIs are
preserved independently. Tests in `persistence::data::hf_artifact::tests` cover
RHF/UHF round trips, rank reduction, open-shell occupations, absent HF, integral
preservation, invalid metadata, and corrupt payloads. No numerical method or
energy tolerance is changed by this persistence addition.

These structural checks do not recompute energies, overlap orthonormality,
canonicality, or physical reliability. `RestoreFromRustiQ` reconstructs converged
RHF/UHF/ROHF solutions from saved converged orbitals, with compatible AO ERIs when
present. `RustiQData::restore::<T>()` delegates to this trait. Restoration
validates the artifacts it reads and the resolved context, rejects a mismatched
requested reference, and never runs SCF or computes ERIs. MP2 requires stored
AO ERIs and returns a typed error if the restored reference has none.
It recomputes one-electron integrals and the occupied-orbital density to recover
kinetic and nuclear-attraction components; the electron-repulsion component is
the persisted electronic energy minus these terms. Reconstructed components can
differ from the original summary because final orbital and SCF densities can
differ within the convergence tolerance. Persisted HF energies and diagnostics
are preserved. Unpersisted execution timings are zero. This requires no wire-format change.
The CLI's `artifact export --format molden` reads the saved HF artifact and
the resolved context without restoring an executable HF solution. It
reconstructs representable contracted shells from the effective normalized AO
components and reorders the orbital coefficient rows for Molden. This requires
no extra fields in V1 and no AO ERIs. The original shell grouping and
contraction provenance are still absent. See the
[portable bundle guide](src/user-guide/portable-bundles.md#export-orbitals-to-molden)
for supported shells and CLI selection. SCF and DIIS restart remain outside
the V1 contract.

The generic SCF persistence entry point is `ScfSolution<M, Converged>::to_artifact`,
available when the method descriptor implements `PersistScf`. Its associated
`Artifact` selects the versioned storage contract and value type. Each method
owns its context identity, conversion and artifact validation; the generic layer
requires no common orbital layout, HF summary, or retained AO integrals.
RHF, UHF and ROHF descriptors implement this contract using `ConvergedHfArtifact`.
`ConvergedHf::from_solution` is a runtime HF convenience adapter to the same path.

## Converged HF artifact V2

The representation `rustiq-converged-hf-orbitals-v2` uses the same path,
orbital payloads, identity, and validation rules as V1. Its JSON `version` is
`2` and it adds the required `integral_backend` field: `stored`, `direct`, or
`density-fitting`, recording the backend actually used during HF. A
density-fitting context and `density-fitting` backend must occur
together. The representation
and JSON version must agree. V1 records have no backend field because they
predate direct HF; they restore with the stored backend regardless of whether a
separate AO ERI artifact is present. Creating an artifact from a restored
solution writes V2 with explicit stored provenance. Forwarding an existing V1
artifact without recreating it preserves its representation.
New solutions record the actual backend even when automatic selection chose it.
Older readers that only understand V1 cannot use the V2 representation.

New Direct ROHF V2 records include `rohf_direct_spin_focks`, a pair of NPY
payload references `alpha` and `beta` at
`orbitals/reference-fock/alpha.npy` and `orbitals/reference-fock/beta.npy`.
Each matrix is finite binary64 with shape
`[effective_rank, effective_rank]` in the archived shared molecular orbital
basis. These are the physical spin Focks of the accepted determinant,
including the original Direct HF screening, not the effective ROHF
operator. Copy and verification operations use the same size, digest and
shape checks as the orbital payloads. The field is only allowed with the
`rohf` reference and `direct` backend. Older Direct ROHF V2 records without
it remain inspectable but cannot run ROHF-MBPT(2); rerun HF from the original
input. The AO snapshot does not contain original shell screening groups,
and readers must not silently rebuild a different Fock operator.
