# Portable RustiQ format V3 metadata extension

This document defines the V3 extension to the [logical persistence format
V1](persistence-format-v1.md). V3 retains the earlier archive layout, scientific
snapshots, payload references, and artifact encodings. It adds user metadata to
each portable calculation entry. Readers accept V1 archives, where metadata is
absent, V2 archives, and V3 archives. Writers emit V3 for bundles with metadata
and V1 otherwise. The separate
directory-backed AO ERI cache remains at format version 1.

## Calculation metadata

Each object in the root `calculations` array may contain an optional
`metadata` object. An absent field means empty metadata. Metadata does not
participate in scientific identity, compatibility checks, artifact reuse, or
calculation selection.

Metadata values may be strings, booleans, signed 64-bit integers, finite
binary64 numbers, arrays of those values, and nested objects. Null, unsupported
runtime values, out-of-range unsigned integers, non-finite numbers, nesting
deeper than 64 levels, and more than 10,000 nodes (including containers and
the root object) are invalid. Floating-point values follow normal IEEE-754
binary64 rounding.

Keys are arbitrary Unicode strings and have no identity semantics. The
conventional `metadata.label` string is optional display text; labels may be
missing or duplicated and never replace the zero-based calculation index.

V1 archives remain readable and yield empty metadata for every entry. When a
V1 archive is read and written again without adding metadata, the resulting
portable bundle remains V1.
V1 readers reject V3 by its version number; callers that need V3 metadata must
use a V3-capable reader.

The batch JSON result and `rustiq artifact inspect --format json` expose each
calculation's metadata alongside its result or archive entry. The normative
output contracts are in
[`schemas/calculation-output-v3.schema.json`](../schemas/calculation-output-v3.schema.json),
[`schemas/batch-output-v3.schema.json`](../schemas/batch-output-v3.schema.json),
[`schemas/artifact-inspection-v3.schema.json`](../schemas/artifact-inspection-v3.schema.json),
and [`schemas/post-scf-output-v3.schema.json`](../schemas/post-scf-output-v3.schema.json).

## Defensive reading limits

The portable bundle manifest is limited to 16 MiB uncompressed and a ZIP
archive to 16,384 members. The 16 MiB central-directory limit and all other
[V1 defensive limits](persistence-format-v1.md#defensive-reading-limits)
remain unchanged. Writers and readers enforce these same portable limits.
Earlier RustiQ implementations with smaller limits may reject large bundles,
including V1 bundles without metadata. The directory-backed integral cache
retains its 1 MiB manifest limit.

Inline geometries retain the original runfile as source provenance; the exact
requested and resolved geometries are stored in the scientific snapshots. No
synthetic XYZ source is added. File-based geometries still retain the original
XYZ source bytes.
