# Portable RustiQ format V2 metadata extension

This document defines the V2 extension to the [logical persistence format
V1](persistence-format-v1.md). V2 retains the V1 archive layout, scientific
snapshots, payload references, and artifact encodings. It adds user metadata to
each portable calculation entry. Readers accept V1 archives, where metadata is
absent, and V2 archives. Writers emit V2 for portable bundles. The separate
directory-backed AO ERI cache remains at format version 1.

## Calculation metadata

Each object in the root `calculations` array may contain an optional
`metadata` object. An absent field means empty metadata. Metadata does not
participate in scientific identity, compatibility checks, artifact reuse, or
calculation selection.

Metadata values may be strings, booleans, signed 64-bit integers, finite
binary64 numbers, arrays of those values, and nested objects. Null, unsupported
runtime values, out-of-range unsigned integers, non-finite numbers, nesting
deeper than 64 levels, and more than 10,000 values are invalid. Floating-point
values follow normal IEEE-754 binary64 rounding. An integer coordinate or
metadata number that exceeds the exactly representable binary64 integer range
is rejected at the input boundary when its original integer form is still
available.

Keys are arbitrary Unicode strings and have no identity semantics. The
conventional `metadata.label` string is optional display text; labels may be
missing or duplicated and never replace the zero-based calculation index.

V1 archives remain readable and yield empty metadata for every entry. When a
V1 archive is read and written again, the resulting portable bundle is V2.
V1 readers reject V2 by its version number; callers that need V2 metadata must
use a V2-capable reader.

The batch JSON result and `rustiq artifact inspect --format json` expose each
calculation's metadata alongside its result or archive entry. The normative
output contracts are in
[`schemas/calculation-output-v1.schema.json`](../schemas/calculation-output-v1.schema.json)
and
[`schemas/artifact-inspection-v1.schema.json`](../schemas/artifact-inspection-v1.schema.json).
