# ADR-0012: The SHACL validation stack (shacl + rudof_rdf)

- Status: accepted
- Date: 2026-11-29
- Goal: G1.9 (Ontology and SHACL shapes)
- Supersedes: the `rudof` choice of docs/adr/0002 for shape validation only;
  every other part of that decision (oxigraph as the store, eyeron for rules,
  reasonable for closure) stands.

## Context

G1.9 guards ingest: a document that violates the table-tennis SHACL shapes is
quarantined with the report the shapes produce instead of entering the graph.
ADR-0002 pinned `rudof` 0.1.12 (2024-08-13) for that job, and the deferral was
carried in docs until this goal.

The pin is a dead end. `rudof` 0.1.12 declares caret requirements on
`shacl_ast`, `shacl_validation`, and `srdf`, which resolve to the current
releases of those crates; the APIs they removed no longer compile against
rudof's code. Building rudof 0.1.12 today fails, and the 0.2.x line of the
family it wraps is equally unusable: `shacl_ast`, `shacl_ir`, and `shacl_rdf`
stopped receiving releases in April 2026 while their transitive dependencies
(`prefixmap`, `rudof_iri`, `rudof_rdf`, `srdf`) kept publishing, so a build of
the 0.2.x family resolves to versions its code does not accept (verified by
compiling the family standalone: 13 errors in `shacl_ast`, whose
`IriRef::iri` call passes an `iri_s::IriS` where the resolved `prefixmap`
0.2.20 expects a `rudof_iri` type).

The rudof project itself moved on. It unified the shacl crates into the single
`shacl` crate from 0.2.13 onward and folded `iri_s` into `rudof_iri`, so the
family releases as one train again.

## Decision

Adopt the two crates of that train that the validation needs, without the
`rudof` wrapper:

- `shacl` 0.3.42 (2026-11-24) for SHACL parsing, compilation, and validation,
  with the default features off;
- `rudof_rdf` 0.3.42 (2026-11-24) for the RDF term, reader, and data-graph
  layer the validator walks.

`shacl` with default features off keeps `sparql_service` — and with it
oxigraph, reqwest, and tokio — out of the graph; the native in-memory engine
covers the whole SHACL core constraint set the game ontology uses, and no
shape in it needs `sh:sparql`. The stack builds and runs against the oxrdf
minor the store already resolves, so no new RDF implementation enters the
workspace.

Verified before adoption: a standalone probe compiles `shacl` 0.3.42 plus
`rudof_rdf` 0.3.42 with no oxigraph, reqwest, or tokio in the graph, and
validates a conforming document to a clean report and a broken one to a
violation per broken constraint.

## Alternatives

| Option | Why rejected |
| --- | --- |
| `rudof` 0.1.12 (the pin of ADR-0002) | Does not compile against the current releases of its own dependency family; the crate has had no release since 2024-08-13. |
| The 0.2.x line (`shacl_ast`/`shacl_ir`/`shacl_rdf`/`shacl_validation`) | Stale upstream: its releases stopped in April 2026 while its transitive dependencies kept moving, so caret resolution always lands on incompatible versions. |
| A hand-written constraint checker | The shapes are the contract; a second implementation of SHACL semantics is a second thing to review and a way for the two to disagree. |
| A separate validation sidecar | G1.9 validates in-process on the assert path; a sidecar adds a service boundary and a second deployment for no product gain. |

## Consequences

- The shape validator is an embedded library, as ADR-0002 intended: no sidecar,
  no JVM, ~$0 hosting.
- Both crates are single-owner (Jose Emilio Labra Gayo, no publish team), which
  is recorded in the dependency watchdog rows added with the adoption.
- The validation reads canonical N-Triples, so the bytes the commit id
  addresses are the bytes the shapes judge.
- SHACL-SPARQL constraints are unavailable in this configuration. No shipped
  shape uses them, and a shape that needs one is a change of this decision
  rather than a silent feature gap.
- The older ADR-0002 wording about rudof stays as the historical record; the
  docs that describe the current stack (docs/04-reasoning-rules.md §2) name the
  crates adopted here.