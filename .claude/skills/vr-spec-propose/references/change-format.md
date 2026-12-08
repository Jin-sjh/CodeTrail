# Change format

Changes and specs live inside the project's `.viberigor/` directory, next to the workflow and rules. Everything is plain files; no command-line tool is involved.

## Layout

```
.viberigor/
├── specs/                         main specs: what the system does today
│   └── <capability-path>/spec.md
└── changes/
    ├── <change-name>/             one active change
    │   ├── change.yaml
    │   ├── proposal.md
    │   ├── design.md
    │   ├── tasks.md
    │   ├── specs/<capability-path>/spec.md    delta specs
    │   ├── source/                optional: the requirements document as received
    │   ├── verification.md        added during implementation
    │   └── knowledge.md           added before archiving
    └── archive/YYYY-MM-DD-<change-name>/
```

- `<change-name>` is kebab-case and names the change ("add-order-export").
- `<capability-path>` is the spec directory relative to `specs/` ("user-auth" or "identity/user-auth"). Keep an existing capability's exact path; follow the project's existing organization for new ones.
- Directories are created when something is first written into them; do not create empty ones.

## source/

Present only when the change started from a requirements document. Copy the document in with its original file name. When it is a format an agent cannot read directly (Word, PDF), put a converted `<original-name>.md` beside it; the proposal's Source section says which file is authoritative. A later version from the requester goes in as another file with the version in its name; the earlier ones stay. Files here are a record of what was received: never edit them, and never treat them as the requirement once the proposal is confirmed.

## change.yaml

```yaml
created: YYYY-MM-DD
```

Two optional keys:

- `skip_specs: true`: the change alters no spec-level behavior (pure refactor, tooling, docs), so it has no delta specs. Never invent a requirement to avoid this key.
- `retire_capabilities: true`: allows a sync to delete a main spec whose last requirement this change removes.

## Artifact order

`proposal.md` → delta specs and `design.md` → `tasks.md`. Re-read the earlier files from disk before writing a later one; the user may have edited them.

## Delta spec

```markdown
# Spec Delta

## Purpose

Only for a brand-new capability. One or two sentences, 50+ characters.

## ADDED Requirements

### Requirement: User can export data
The system SHALL allow users to export their data in CSV format.

#### Scenario: Successful export
- **WHEN** user clicks "Export"
- **THEN** system downloads a CSV file with all user data

## MODIFIED Requirements

### Requirement: Existing Feature
The whole updated requirement, with every scenario that survives the change.

#### Scenario: Scenario the main spec already has
- **WHEN** ...
- **THEN** ...

## REMOVED Requirements

### Requirement: Legacy export
**Reason**: Replaced by the new export system
**Migration**: Use the new export endpoint

## RENAMED Requirements

- FROM: `### Requirement: Old Name`
- TO: `### Requirement: New Name`
```

Rules:

- A spec is a behavior contract: observable behavior, inputs, outputs, error conditions, external constraints. Internal names, library choices and implementation steps belong in `design.md` or `tasks.md`.
- Each requirement is `### Requirement: <name>` followed by its statement, using SHALL or MUST. One behavior per requirement; keep the statement to 500 characters and move examples and edge cases into scenarios.
- Each scenario is `#### Scenario: <name>` with exactly four hashes, a `- **WHEN**` (or `GIVEN`) line and a `- **THEN**` line. Every requirement has at least one scenario.
- MODIFIED: copy the entire requirement block from the main spec, header text unchanged, then edit it. A partial block loses detail when it is merged. To add a concern without changing existing behavior, use ADDED.
- REMOVED: give **Reason** and **Migration**.
- `## Purpose` goes only in the delta for a new capability. To change an existing capability's Purpose, edit the main spec directly.
- A change has at least one delta spec unless `change.yaml` sets `skip_specs: true`.

## Main spec

```markdown
# <capability> Specification

## Purpose
What this capability does and why it exists.

## Requirements

### Requirement: User can export data
The system SHALL allow users to export their data in CSV format.

#### Scenario: Successful export
- **WHEN** user clicks "Export"
- **THEN** system downloads a CSV file with all user data
```

A main spec never contains delta headers (`## ADDED Requirements` and the like).

## tasks.md

- Group tasks under numbered `##` headings. Each tracked task is `- [ ] X.Y <description>`.
- Only `[x]` (any case or spacing) counts as done. Lines without a checkbox are not tracked.
- Under each task, plain `-` bullets carry the detail: `Files`, `Steps`, `Verify`, and `Depends on` when it has prerequisites. Detail bullets never use checkboxes.
- A task that changes no behavior carries `No test needed: <reason>`; its `Verify` line is the build and rule checks.
- A task is small enough to finish and verify on its own. A dependency always appears earlier in the file.
- Each group lands the tests and docs its own work calls for. A final group is for integration checks only.
