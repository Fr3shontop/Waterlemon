# Architecture decisions (ADR)

This directory records decisions that are hard to reverse or whose reason is not visible in the code.

| No. | Decision | Status |
| --- | --- | --- |
| [0001](0001-project-name.md) | The project and the binary are called Waterlemon | accepted |
| [0002](0002-target-version-and-data-sources.md) | The target is 26.3 and the official `server.jar` is the source of truth | accepted |
| [0003](0003-license.md) | The server code is licensed under GPL-3.0-only | accepted |
| [0004](0004-registry-data.md) | Registry data is committed as generated Rust code | accepted |
| [0005](0005-world-generation.md) | Parameters of the world generator are committed, structure templates are not | accepted |

## Adding a decision

1. Create a file `NNNN-short-title.md` with the next number.
2. Give the status, the date and the sections Context, Decision and Consequences.
3. Add a row to the table above.

An accepted decision is not rewritten. If it changes, a new ADR is created and the old one gets the status "superseded by NNNN".
