---
name: vr-spec-propose
description: Create or continue a change under .viberigor/changes/ with its planning artifacts - proposal, delta specs, design and tasks. Use when a requirement needs a written proposal, when an existing requirements document must be turned into a proposal, when the specs or the task list for a change must be drafted or revised, or when the user asks to propose or plan a change.
license: MIT
---

Create a change and write its planning artifacts.

**Planning boundary**: this skill writes planning artifacts only. Do not edit project code, and do not start implementing when the artifacts are done, even if the original request asked for a build or a fix.

The artifacts, in dependency order:

| Artifact | File | Answers |
|---|---|---|
| proposal | `proposal.md` | why, what changes, acceptance criteria |
| specs | `specs/<capability-path>/spec.md` | what the system must do (a delta, not the main spec) |
| design | `design.md` | how |
| tasks | `tasks.md` | the implementation steps |

File formats and rules are in [change-format.md](references/change-format.md); read it before writing. Templates are in [templates/](templates/).

**Which artifacts to write**: when a workflow stage calls this skill, write only the artifacts that stage asks for and stop. Called on its own, write all four. A workflow may ask for `design.md` before the delta specs; both depend only on the proposal, so follow the order the workflow gives.

## Steps

1. **Understand the request**

   If the request is unclear, ask what the user wants to build or fix. Derive a kebab-case change name ("add user authentication" → `add-user-auth`).

   Ask before creating anything when an ambiguity would change scope, observable behavior, compatibility or acceptance criteria. For minor details, make a reasonable assumption and record it in the artifact.

   **When the user provides a requirements document**, it is the input: do not re-ask what it already settles. Read it in full, list what it leaves out or leaves vague against the proposal's required sections, and list where it contradicts the main specs, the architecture docs or the code's actual behavior. Ask only about those gaps and conflicts. Once the change directory exists, copy the document into its `source/` directory as described in the format reference; if it contains customer data, secrets or anything else that should not enter the repository, stop and ask the user before copying.

2. **Find or create the change directory**

   Look in `.viberigor/changes/` (ignore `archive/`). If a change with this name exists, continue it; do not create a second one. Otherwise create `.viberigor/changes/<change-name>/` with `change.yaml` as described in the format reference. Do not create other directories ahead of time; `.viberigor/specs/` and `.viberigor/changes/archive/` appear when a sync or an archive first writes into them.

3. **Inspect the project before drafting**

   Read the relevant implementation, nearby tests, configuration and docs. Read every main spec in `.viberigor/specs/` that looks related, in full, including scenarios. Ground scope, approach and tasks in what you find; separate observed behavior from assumptions; surface conflicts with existing specs instead of silently picking a side. Do this discovery now rather than leaving "explore the codebase" as a task.

4. **Write each requested artifact, in order**

   Before each one, re-read the artifacts it depends on from disk. Use the matching template for structure and follow the rules below. Confirm the file exists after writing, then say "Created <artifact>".

5. **Report**

   The change name and location, each artifact written with one line on its content, any artifact skipped and why, and what is still open.

## Artifact rules

**proposal.md**

- Why in one or two sentences. What Changes as specific bullets, breaking changes marked **BREAKING**.
- Classification, Existing Behavior To Preserve and Acceptance Criteria are filled in; each acceptance criterion can be checked by a test, a command or an observable result.
- Capabilities is the contract with the specs: every capability listed gets a spec file. Reuse an existing capability's exact path rather than adding a near-duplicate. List a capability as modified only when its requirements change, not just its implementation.
- No capability at all means the change alters no behavior: set `skip_specs: true` in `change.yaml`.
- Written from a requirements document: fill in Source with the document's path under `source/`, its date or version, and what the clarifying questions added. Existing Behavior To Preserve is checked against the architecture docs and the code, not copied from the document. Without a document, delete the Source section.
- One to two pages. How it is built belongs in `design.md`.

**specs**

- One delta file per capability in the proposal, written one at a time; say which capability before each. Do not rewrite a delta that already exists unless asked.
- For a modified capability, confirm the path exists under `.viberigor/specs/` and follow the MODIFIED rules in the format reference.

**design.md**

- Fill every section of the template; write "None" rather than deleting a section, except Checkpoints (L3 and above only) and Open Questions.
- Decisions state why this over the alternatives. Open Questions holds only unknowns that can wait; anything that would change the specs, the approach or the tasks is resolved with the user now.

**tasks.md**

- Check `design.md` for open questions that would change what gets built and resolve them first.
- Every task has `Files`, `Steps` and `Verify` detail bullets, and `Depends on` when it has prerequisites. `Verify` names the exact command, test or observable result. Detail bullets never use checkboxes.
- Order by dependency. Keep each task small enough to finish and verify on its own.
- A task that changes no behavior says `No test needed: <reason>`.

## Guardrails

- Planning only: no project code, no implementation.
- Re-read dependency artifacts from disk, not from memory of the conversation.
- Never write a main spec under `.viberigor/specs/` from this skill; main specs change only through `vr-spec-sync` or `vr-spec-archive`.
- If the project's rules or context files constrain an artifact, apply them without copying their text into it.
