# Unreleased (codeandsolder/step-p21-fast)

- Preserve optional EXPRESS schema version identifiers through parsing, IR and generated modules.
- Parse wrapped Base64 signature sections, accepting both standard spellings of the opening token and validating the lexical payload.

- Recognize Part 21 print controls in separators, strings and binary payloads;
  prohibit them within ANCHOR and REFERENCE sections and resource tokens.
- Reject non-consuming parser elements in repetition combinators.

- Bound nested aggregate and typed value parsing to a shared 128-level stack
  budget, including ANCHOR values, returning a diagnostic rather than
  overflowing on pathological input.

- Evaluate derived STRING and BINARY expressions with actual sequence
  values, including concatenation, qualifiers and referenced attributes.
  Reconcile sibling derivations by content before taking numeric observations.

- Generate lightweight borrowed Part 21 wire layouts and original declared
  attribute slots with expressc --wire, supporting inherited and externally
  mapped entity components without allocating or hydrating typed tables.

- Evaluate inclusive STRING and BINARY range qualifiers in numeric length
  observations, including nested qualifiers, SELECT alternatives and referenced
  values, without allocating substrings or copying bits.

- Compile indexed SELECT qualifier descriptors as finite graphs, preserving
  recursive named aliases without imposing a fixed wrapper depth or expanding
  repeated declaration paths.

- Add canonical Part 21 text serialization for unsigned exchanges and decoded
  AST records, including BINARY, Unicode, anchors and external references.
  Reject malformed wire values and signed exchanges rather than emitting
  invalid text or invalidated signatures.
- Share schema-independent DATA-section indexing, reference traversal, alias
  rewriting, adjacency queries and detached-descendant collection.
- Emit external crate paths by default from expressc; internal code generation
  is available explicitly with --internal.

- Index SELECT-valued ordered aggregates and sequences according to the
  actual selected wire declaration, including nested choices, aliases,
  referenced alternatives and subsequent entity navigation.

- Capture only the selected observation for constant aggregate indices and
  avoid per-character or per-bit observation allocation for STRING and BINARY
  element length queries, including referenced sequences.

- Evaluate indexed LIST and ARRAY observations in numeric expressions,
  including nested aggregates, referenced values and selected entity paths.
  Preserve lexical index scope and the owning instance’s ARRAY bounds.

- Dispatch graph attribute reads by actual entity facets, including distinct
  same-named declarations and renamed inherited attributes. Ambiguous or
  missing actual attributes yield indeterminate observations, while multiple
  names of one logical slot do not create false ambiguity.

- Navigate entity-valued SELECT alternatives and connected subtype groups
  in numeric expressions. Preserve explicit group membership independently
  of inherited attribute identity and defer forward observations atomically.

- Evaluate numeric derivations with an explicit work stack and cache values
  by logical attribute observation and entity identity. Deeply shared graph
  dependencies no longer consume the Rust call stack or expand exponentially.

- Compile numeric attribute paths through entity references, retaining only
  schema-selected target observations and effective derivation dependencies.
  Resolve multi-hop paths across sections and detect recursive derivation cycles.
- Generate finite Rust layouts for recursive scalar entity references by
  identifying by-value layout cycles, including cycles through inheritance.

- Defer numeric domain predicates that read referenced defined values, including
  alias chains and derived expressions. Capture only required input observations
  and validate width, cardinality and precision atomically on target arrival.

- Check aggregate uniqueness by resolved defined-value equality, including
  inline/reference mixtures, alias chains and unordered nested aggregates.
  Defer only unresolved comparisons, intern shared recursive values without
  expanding their trees, and preserve entity identity semantics.

- Validate referenced defined-type payloads against narrowed attribute
  domains, including dynamic source bounds, alias chains and nested values.
  Preserve atomic section ingestion and report invalid referred values.

- Collect typed graph-reference obligations during hydration, validate known
  target identities and ancestry before atomic section commits, and resolve
  forward references incrementally across DATA sections. Expose explicit graph
  completeness validation without recursively expanding cyclic entities.

- Validate narrowed explicit attribute domains against the original wire
  encoding, including numeric specialization, optionality, nested aggregate
  restrictions, and SELECT identities. Apply every facet restriction to the
  shared original slot; do not generate duplicate fields.

- Evaluate numeric DERIVE expressions during domain validation, preserving
  original attribute identity and omission markers. Resolve the effective
  declaration across all facets, detect cycles and ambiguous overrides, and
  memoize evaluated derived values within each instance projection.
- Preserve both old and new names for RENAMED attributes; reject redeclaration
  via a group that did not declare the attribute. Reconcile simultaneous
  numeric derivations by their values rather than choosing an arbitrary facet.

- Compile instance-dependent numeric specifications to typed postfix instructions
  referring to original attribute slots. Share constant folding and runtime
  arithmetic; validate forward/inherited attributes in both Part 21 mappings.
  Support arithmetic, ABS, SIZEOF, LENGTH, BLENGTH and qualified SELF reads.

- Parse expression-based STRING/BINARY widths and REAL precision; resolve
  arithmetic and schema constants with a shared checked numeric evaluator.
  Resolve inherited attribute visibility before folding constants. Preserve
  dynamic specifications and reject unsupported precision explicitly.

- Normalize nested SELECT alternatives and entity subtype projections into
  a finite set of concrete wire identities, deduplicating diamonds and
  preserving explicitly named alias wrappers. The same closure drives domain
  validation, Rust variants and graph lookup.

- Preserve exact EXPRESS enumeration labels through generated Serde mappings,
  including labels which collide when converted to Rust PascalCase. Reject
  duplicate declarations and unknown members.
- Encode BOOLEAN and LOGICAL with the standard T/F/U labels; explicit Serde
  renames now specify enumeration wire identities, without inflection.
- Parse EXPRESS binary expression literals and Part 21 binary ANCHOR items.

- Support packed EXPRESS BINARY values, arbitrary bit lengths and Part 21
  hexadecimal encoding; validate bit widths and significant padding.
- Preserve exact EXPRESS integer literals and evaluate static bounds without
  floating-point rounding; reject out-of-range constant bounds.
- Decode EXPRESS encoded string literals as four-byte Unicode character codes
  and doubled apostrophes as a single character.

- Preserve aggregate kind, static bounds, uniqueness and optional ARRAY slots
  in EXPRESS IR; validate cardinalities and nested domains during hydration.
  Dynamic bounds report a typed unsupported-evaluation error.
- Decode defined type scalar and aggregate parameters without conflating them
  with one-field entity records. Validate fixed and maximum string widths.
- Require whole EXPRESS keyword tokens instead of matching identifier prefixes.
- Decode STEP string control directives and doubled reverse solidi before
  checking character widths, including all nine legacy ISO 8859 code pages.

- Resolve redeclared explicit attributes to their original wire slots; derived
  redeclarations require the asterisk marker, distinct from optional unset
  values. Preserve derived state in generated holders and owned values,
  including sibling projections of complex instances.

- Retain multi-leaf external instances under one file-wide ID, validate all
  partial records atomically, and index concrete leaf projections.
- Expose nonrecursive graph access through `EntityTable::get_holder`,
  `matching_holders`, and `PlaceHolder::resolve_holders`. Owned lookup
  rejects ambiguous leaf projections rather than silently selecting one.
- Enforce symbolic subtype constraints, abstract declarations and TOTAL_OVER
  coverage during hydration; parse comma-separated TOTAL_OVER names.
- Generated tables no longer derive Eq or store redundant SELECT maps.
  SELECT access projects the actual stored alternatives.

- Decode flat STEP inheritance records directly into generated entity holders,
  sharing borrowed attribute slices for diamond inheritance. Support external
  mapping of an entity with a single concrete leaf and reject malformed partial
  records atomically. Inherited fields are concrete holders, not references.
- Deduplicate instance IDs in polymorphic table iteration, using the same
  selection semantics as individual lookups.
- Remove unused generated AP201/AP203 Rust files; retain the EXPRESS sources
  and generate typed schemas on demand.

- Keep EXPRESS subtype constraints symbolic, project singleton alternatives
  without exponential expansion, and reject invalid inheritance graphs.
- Canonicalize EXPRESS identifiers case-insensitively and retain exact STEP
  keywords in generated holders and SELECT variants.
- Unify typed table dispatch across named and positional storage, including
  aliases and holder macros; reject ambiguous wire keywords.

- Preserve nested and empty Serde aggregates, reject non-record top-level values,
  validate serialization keywords and report serialization errors separately.
- Borrow AST strings during deserialization, preserve transparent wrappers,
  reject excess aggregate elements and decode nested named structs consistently.
- Unify complete-input parsing across STEP entrypoints, accept legal outer
  remarks, and reject trailing non-remark EXPRESS component input.
- Index EXPRESS declarations by scope and name, reject duplicate declarations
  and cyclic aliases before code generation, and make namespace access fallible.
- Resolve entity references with an explicit active-path context, detect cycles,
  and preserve errors from matched SELECT alternatives.
- Make generated table appends atomic on decoding errors and duplicate IDs,
  and reject empty complex entity instances.

- Generate span-aware diagnostics directly with syn errors and resolve dependency aliases once per derive invocation; remove proc-macro-error2.

- Use fixed-size boxed strings for typed parameter keywords and constant
  occurrence names, reducing the memory footprint of every AST parameter.
  These public payloads are now `Box<str>`, not growable `String` values.

- Flatten parameter classification and scan whitespace/comment delimiters
  directly. Share numeric and parenthesized-list parsing between DATA
  parameters and ANCHOR items; fix decimal anchors and support resource
  items without dereferencing the URI.

- Dispatch STEP parameter alternatives by their first byte, share numeric
  prefix scans, and accumulate repeated grammar productions into a single
  vector while preserving recoverable-tail and fatal-error behavior.

- Build, lint, and test on the shared dated fleet nightly; remove the
  unsupported stable MSRV promise and the floating formatter installation.

- Scan STEP keyword continuations with safe portable SIMD, preserving ASCII
  token boundaries and scalar-tail handling.
- Scan strings, URI delimiters, tags and signatures without temporary character
  vectors; preserve doubled quotes and Unicode.
- Reject unconsumed nonseparator input in complete exchange parsing.
- Canonicalize EXPRESS entity sets at construction and report invalid namespace
  indices as typed semantic errors instead of panicking.

- Enforce file-wide instance ID uniqueness in generated named and positional
  `TableInit` implementations, including appended DATA sections, rather
  than checking only within each EXPRESS entity type's map.
- Reject surplus positional attributes when deserializing STEP records into
  ordinary Serde structs instead of silently discarding their data.
- Reject finite-range overflow in STEP real-number parsing and refuse to
  serialize NaN or infinity as unrepresentable real parameters.
- **Breaking semantic correction:** retain the `!` prefix of user-defined
  STEP keywords in both parsing and serialization; `Record::name` now
  distinguishes `!CUSTOM` from standard `CUSTOM` instead of aliasing them.

- Recognize ignorable STEP comments by borrowing their original source text;
  preserve the public comment parser's owned return type while avoiding
  temporary character-vector and string allocations on the common parse path.
- Report only the actually unconsumed suffix for trailing STEP input errors,
  rather than repeating the entire original input.
- Reject duplicate entity IDs before deserializing or modifying the first record;
  preserve table state when a duplicate is encountered.
- Remove intermediate allocations from complex-record deserialization while
  preserving its original component order and returning typed errors for
  invalid Serde visitor operations rather than panicking.
- Normalize Rust Serde struct names to valid uppercase STEP record
  keywords, including nested typed parameters, with round-trip AST tests.
- Encode serializable Rust unit enums as STEP enumeration parameters
  rather than STEP strings, and reject non-struct top-level values rather
  than manufacturing unnamed/invalid records.
- Enforce Serde map's one-key/one-value consumption state consistently
  for simple STEP records and struct field maps, rejecting invalid visitor
  sequences without replaying values.
- Fix remaining-length reporting for STEP parameter sequences and report
  truncated record fields/empty SELECT mappings as errors, with regressions.

- Add explicit `#[holder(eq)]` support to generate `Eq` for named,
  tuple, and enum holders when their fields permit it; no `Eq` is imposed on
  floating-point holders. This fixes strict Clippy warnings in downstream CAD crates.

- [#8](https://github.com/codeandsolder/step-p21-fast/pull/8): Deduplicate
  ENTITY and tuple TYPE holder visitor/table code generation and unify
  `TableInit` dispatch; return Serde errors for malformed records and support
  positional `HashMap` tables with indexed holder attributes.

- Adopted pinned shared managed-sccache Rust CI, strict `rust-skills2` linting,
  fleet Renovate policy, a tracked lockfile, and EXPRESS AP201/AP203 grammar
  checks.
- Removed inherited proc-macro parser panics, improved error reporting in the
  EXPRESS compiler CLI, and made `step-p11::codegen::rust::rustfmt` fallible.
- Replaced parser integer/real overflow and unsupported serialization panics
  with structured errors, and added boundary and invalid-input regression tests.
- Replaced the generated `IntoOwned` blanket Clippy allowance with correct
  shorthand fields. Cleaned up documentation, imports, and outdated test debug
  prints; repaired broken rustdoc links.
- **Breaking API changes:** `AST` is now `Ast`, `URI` is now `Uri`,
  `Header` fields are `description`, `name`, and `schema`, and
  `rustfmt` returns `io::Result<String>`. Downstream projects must adapt
  when upgrading to the new commit.
- The Part 21 parser acceleration was merged **separately** as fork PR #1
  (`2f5e217`), and its Git dependency submodule repair as PR #2
  (`17da5a2`); this adoption work is based on both and does not duplicate
  those commits.

# 0.1.1 (2026-08-18)

- `step-p21-derive`: the generated `IntoOwned` impl carries
  `#[allow(clippy::redundant_field_names)]`.

  `#into_owned` expands to the field's own identifier whenever a field needs no
  conversion, so the derive emitted `field: field` and the lint fired in the
  CONSUMER. `#[automatically_derived]` was already present and does not help: it
  marks an impl for rustdoc and a handful of rustc diagnostics, and suppresses no
  clippy lint.

  Measured on one consumer with its own scoped allow removed: **153 errors before,
  0 after.** Every span pointed at that crate's field DECLARATIONS, because that is
  where the macro expands -- so the only remedies available to it were editing 153
  sites it did not write, or a blanket allow that would also have hidden its own
  redundancy.

  Generated code must not lint in the crate that invoked the derive.

# Fork: step-p21 0.5.0 (2026-08-04)

Forked from [`ricosjp/ruststep`](https://github.com/ricosjp/ruststep) at
`cd89e5a` (upstream `master`, 2025-03-20). The fork exists because
`ruststep-v0.4.0` (2024-09-20) left five commits unreleased, two of which fix
ISO 10303-21 syntax that real CAD exports depend on -- and a `[patch.crates-io]`
entry cannot carry a fix to downstream users.

- `ruststep` renamed to `step-p21`, `ruststep-derive` to `step-p21-derive`. The
  name states the scope: Part 21, the clear-text encoding of the exchange
  structure.
- `step-p21-derive` resolves its runtime path via `crate_name("step-p21")`.
- New `step-p21/tests/unreleased_syntax_fixes.rs` pins the two inherited fixes
  through the public `parse` and `exchange::parameter` entry points: `''` as an
  escaped apostrophe, and `()` as an empty aggregate. Upstream covered each
  sub-parser; these cover the API a caller actually uses.
- `step-p11` / `step-p11-derive` retained unrenamed and unpublished: they are the
  EXPRESS (Part 11) compiler, kept because this workspace's tests use
  `step_p11_derive::inline_express!` to exercise the `Holder`/table machinery.
- Inline `insta` snapshots in `step-p11/tests` were re-ordered: the rename changes
  how rustfmt sorts the generated `use` lines. Generated code is otherwise
  unchanged.

# Changelog

- All notable changes to this project will be documented in this file.
  - The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
  - and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

In addition to original Keep-a-Changelog, we use following rules:

- Use [GitHub Flavored Markdown](https://github.github.com/gfm/)
- Each line in changes SHOULD include a link to Pull Request in GitHub
- Each Pull Request MUST add a line in this file
  - This will be checked by GitHub Actions
- Each Pull Request MAY correspond to one or more lines in this file

## Unreleased

- Benchmark real STEP files and compare complete AST fingerprints; simplify
  sequence and repetition parsing, delimiter scans and checked numeric names.
  The separator scanner now directly returns the unconsumed input.

### Fixed

- Fixes to support parsing of ISO13399 database plib. https://github.com/ricosjp/ruststep/pull/251

## 0.4.0 - 2024-09-20

### Added
- Deserialize `LOGICAL` and `BOOLEAN` by `.T.`, `.F.`, and `.U.` notations. https://github.com/ricosjp/ruststep/pull/231

### Changed
- Remove `field` attr from enumerations. https://github.com/ricosjp/ruststep/pull/233
- Recursive `get_owned` for select type without boxed variant. https://github.com/ricosjp/ruststep/pull/234
- Hide `XXHolderVisitor` in document https://github.com/ricosjp/ruststep/pull/247
- Add document to `XXAnyHolder`. https://github.com/ricosjp/ruststep/pull/248

### Fixed
- Plural class names are converted as is. https://github.com/ricosjp/ruststep/pull/245
- Fixed bug in logical_listeral parser. https://github.com/ricosjp/ruststep/pull/244
- Deseialize `Option::Some`. https://github.com/ricosjp/ruststep/pull/232
- Recursive implementation of `step-p21::tables::EntityTable::{get_owned, owned_iter}` for select types. https://github.com/ricosjp/ruststep/pull/230

### Internal
- `cargo upgrade --workspace` https://github.com/ricosjp/ruststep/pull/240
- Upgrading MSRV, updating dependent packages, and supporting the new clippy https://github.com/ricosjp/ruststep/pull/246

## 0.3.0 - 2022-06-14

### Added
- Deserialize Record as a struct https://github.com/ricosjp/ruststep/pull/228
- Add `step-p21::ast::SubSuperRecord` https://github.com/ricosjp/ruststep/pull/225
- Document and tests for serde mapping in step-p21::ast::de https://github.com/ricosjp/ruststep/pull/220
- Document for step-p21::header https://github.com/ricosjp/ruststep/pull/218
- Design document of step-p21 crate https://github.com/ricosjp/ruststep/pull/214
- Term and definitions https://github.com/ricosjp/ruststep/pull/210
- Introduction to STEP, step-p11 design document https://github.com/ricosjp/ruststep/pull/208
- Formal approach for instantiable complex entity https://github.com/ricosjp/ruststep/pull/203
- Partial complex entities described in ISO-10303-11 Annex B https://github.com/ricosjp/ruststep/pull/200

### Changed
- `step-p21::ast::RValue` is renamed to `Name` https://github.com/ricosjp/ruststep/pull/219
- `step-p21::place_holder` is integrated into `step-p21::tables` https://github.com/ricosjp/ruststep/pull/216

### Fixed
- `SUBTYPE_CONSTRAINT` cannot parse supertype-constraint like `ONEOF` https://github.com/ricosjp/ruststep/pull/205

### Internal
- Document for internal mapping https://github.com/ricosjp/ruststep/pull/226
- Reconstruct documents of ast::de https://github.com/ricosjp/ruststep/pull/229
- Do not use RecordDeserializer for Name https://github.com/ricosjp/ruststep/pull/224
- Use Instantiables instead of Constraint https://github.com/ricosjp/ruststep/pull/206
- Return index from ir::Namespace::resolve https://github.com/ricosjp/ruststep/pull/204
- cargo clippy --fix https://github.com/ricosjp/ruststep/pull/202
- Index named AST https://github.com/ricosjp/ruststep/pull/201

## 0.2.0 - 2022-02-17

### Added
- Re-expose serde and itertools from step-p21 https://github.com/ricosjp/ruststep/pull/199
- Add the module created from AP203. https://github.com/ricosjp/ruststep/pull/185
- Implement `AsRef` and `AsMut` for `XXAny`. https://github.com/ricosjp/ruststep/pull/180
- Implement `AsRef` and `AsMut` in the case of multiple inheritance. https://github.com/ricosjp/ruststep/pull/179
- Implements `AsRef`, `AsMut`, `Deref`, `DerefMut` for subtypes. https://github.com/ricosjp/ruststep/pull/174
- Implements `Serialize` to `step-p21::primitive::Logical`. https://github.com/ricosjp/ruststep/pull/170
- Add derive trait `From` and `Into` to the tuple struct generated by simple type declare. https://github.com/ricosjp/ruststep/pull/169
- `ast::Component` trait for converting from String to AST https://github.com/ricosjp/ruststep/pull/168
- Add fields for tuple structs to `Table`. https://github.com/ricosjp/ruststep/pull/151
- Expose the module `derive_more` in `step-p21`. https://github.com/ricosjp/ruststep/pull/144
- step_p11_derive crate, `step_p11_derive::inline_express!` macro https://github.com/ricosjp/ruststep/pull/158
- Expose `step_p21_derive::*` macros in `step-p21::` namespace https://github.com/ricosjp/ruststep/pull/159
- `#[derive(Holder)]` for tuple struct https://github.com/ricosjp/ruststep/pull/146
- Overview diagram written in asciiflow https://github.com/ricosjp/ruststep/pull/137
- `Tables` from `DataSection` https://github.com/ricosjp/ruststep/pull/139
- impl `FromStr` for `Record` and `DataSection` https://github.com/ricosjp/ruststep/pull/140

### Changed
- Generate Holder struct for TYPE declaration with simple type. https://github.com/ricosjp/ruststep/pull/186
- Replace the methods `xxx_iter` of `Tables` with `xxx_holder`.  https://github.com/ricosjp/ruststep/pull/187
- Cut out `IntoOwned` trait from `Holder`. https://github.com/ricosjp/ruststep/pull/183
- Translates `TYPE` declarations in EXPRESS to Rust tuple struct https://github.com/ricosjp/ruststep/pull/144
- Visitor struct and all fields in Holder struct become public https://github.com/ricosjp/ruststep/pull/160
- Drop unused derive_more, and dyn-clone crate dependencies https://github.com/ricosjp/ruststep/pull/159
- Remove `step_p21_derive::as_holder_visitor!` https://github.com/ricosjp/ruststep/pull/147
- Use Rust 2021 edition https://github.com/ricosjp/ruststep/pull/128

### Fixed
- Incorrect `GENERIC` type handling https://github.com/ricosjp/ruststep/pull/198
- Subtype-Supertype dependency graph generation fixed https://github.com/ricosjp/ruststep/pull/161
- Supertype field is not included in subtypes type https://github.com/ricosjp/ruststep/pull/166
- Generate `Into<XxxAny>` correctly https://github.com/ricosjp/ruststep/pull/176
- Use raw identifier `r#` for reserved words. https://github.com/ricosjp/ruststep/pull/172

### Internal
- impl `SeqDeserializer::size_hint` https://github.com/ricosjp/ruststep/pull/197
- Replace `SeqDeserializer` https://github.com/ricosjp/ruststep/pull/194
- Use `Record` struct in `Parameter::Typed` https://github.com/ricosjp/ruststep/pull/192
- Drop type parameter `T` in `SingleMapDeserializer` https://github.com/ricosjp/ruststep/pull/191
- Use `syn::Type` and other explicit types instead of `proc_macro2::TokenStream` in step-p11/codegen https://github.com/ricosjp/ruststep/pull/184
- Legalize the type declare of `SET` and `LIST`. https://github.com/ricosjp/ruststep/pull/171
- Snapshot testing for step-p21-derive https://github.com/ricosjp/ruststep/pull/175
- Refactoring `step-p11::codegen` https://github.com/ricosjp/ruststep/pull/165
- ignore pending snapshot https://github.com/ricosjp/ruststep/pull/164
- Snapshot testing for step-p11 https://github.com/ricosjp/ruststep/pull/163
- step-p21/tests uses `inline_express!` macro https://github.com/ricosjp/ruststep/pull/160
- Add flag to switch step-p21 internal/external codegen in IR::to_token_stream https://github.com/ricosjp/ruststep/pull/158
- Use rust-cache for faster CI https://github.com/ricosjp/ruststep/pull/156
- Comprehensive tests for step_p21_derive https://github.com/ricosjp/ruststep/pull/147
- Check CHANGELOG is updated in each pull request https://github.com/ricosjp/ruststep/pull/155
- Test for `EntityTables` https://github.com/ricosjp/ruststep/pull/136

## 0.1.0 - 2021-09-28

See https://github.com/ricosjp/ruststep/releases