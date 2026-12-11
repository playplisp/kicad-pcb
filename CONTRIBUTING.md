# Contributing: maintainer workflow

<!-- standing-rules:begin (shared block goes here; do not hand-edit between markers) -->
<!-- standing-rules:end -->

- A decision the maintainer must make arrives as one written proposal: abstract under 150 words, what it blocks, 2-4 options with a recommendation, and one ask. It is not spread across PR comments.
- Review the proposal and its demo, not the diff. The pull request stays as the record behind it.
- Push back before work starts when a request is thin, has no done test, is under-scoped, or is research framed as routine. A maintainer can always say "go anyway".
- Unattended automation runs as a bounded batch: a cap, a gate it must pass, a hard stop. It never merges or grows scope, and it ends in a short report.
- The reviewer of a change is never its author.
- No maintainer is asked to do a step that a script or CI job can do.
- Anything that must run unattended, keeps state, or sends alerts runs as a managed service outside this repository.
