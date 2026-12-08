---
name: vr-spec-sync
description: Merge a change's delta specs into the main specs under .viberigor/specs/, without archiving the change. Use when the main specs must be brought up to date with a delivered change, or when the user asks to sync specs.
license: MIT
---

Merge delta specs from a change into the main specs.

You do the merge yourself: read each delta spec and edit the main spec directly. This allows an intelligent merge, such as adding one scenario without replacing the whole requirement.

## Steps

1. **Select the change**

   Use the name given. Otherwise infer it from the conversation, or pick the only active change in `.viberigor/changes/` (ignore `archive/`). If several qualify, list those that have a `specs/` directory and ask. Announce "Using change: <name>".

2. **Find the delta specs**

   The delta specs are the `spec.md` files under `.viberigor/changes/<name>/specs/`. If there are none, say so and stop. If the caller named a subset, sync only that subset and never widen it; a named file that does not exist is reported, not dropped.

3. **Merge each delta into its main spec**

   For each delta at `specs/<capability-path>/spec.md`, the main spec is `.viberigor/specs/<capability-path>/spec.md`. Read both before editing.

   **The main spec does not exist yet (new capability).** Only ADDED requirements can create it. If the delta has MODIFIED or RENAMED requirements, stop for this capability and report that its main spec does not exist; never invent the missing requirement. Skip REMOVED with a warning. Create the main spec only when there are ADDED requirements to put in it: title `# <capability> Specification`, a `## Purpose` copied verbatim from the delta (a brief TBD placeholder if the delta has none), and `## Requirements` holding the ADDED requirements.

   **ADDED**: add the requirement. If one with the same name already exists, update it to match.

   **MODIFIED**: find the requirement by name and apply the change: new scenarios, changed scenarios, changed statement. Keep scenarios and content the delta does not mention.

   **REMOVED**: delete the whole requirement block. If that would leave the spec with no requirements, the capability is being retired; delete `spec.md` (and its directory once empty) only when all of these hold:

   1. this run removed the requirements that emptied it; the spec was not already empty;
   2. the spec still has its `## Purpose` and nothing besides the title, Purpose, the Requirements header and requirement blocks;
   3. the change's `change.yaml` declares `retire_capabilities: true`;
   4. the file is inside the project's real `.viberigor/specs/` (do not follow a symlink out of it).

   If any condition fails, leave the main spec untouched, stop for this capability, and say which condition blocked it. When only the marker is missing, say that: it is the one thing the user can add. Never leave an empty `## Requirements` section.

   **RENAMED**: find the FROM requirement and rename it to TO.

   **`## Purpose` in the delta**: an existing main spec's Purpose is authoritative; leave it alone.

4. **Self-check every main spec you wrote**

   - No delta headers remain (`## ADDED Requirements`, `## MODIFIED Requirements`, `## REMOVED Requirements`, `## RENAMED Requirements`); every requirement sits under one `## Requirements` section.
   - Every requirement is `### Requirement: <name>` with a SHALL or MUST statement and at least one `#### Scenario:` (four hashes) that has a WHEN or GIVEN line and a THEN line.
   - Each MODIFIED requirement still has every scenario it had before, apart from those the delta changed on purpose.
   - Each REMOVED requirement is gone; each RENAMED one appears under the new name and not the old.
   - Content the delta did not mention is unchanged and in its original order.
   - No two requirements in one spec share a name.

   A failed check means the sync failed: report what differs and do not claim success.

5. **Summarize**

   Per capability: requirements added, modified, removed and renamed; any new spec left with a TBD Purpose; any capability retired, naming the deleted file and its Purpose and how to recover it from version control.

## Main spec format

```markdown
# <capability> Specification

## Purpose
Short description of what this capability does and why it exists.

## Requirements

### Requirement: New Feature
The system SHALL do something new.

#### Scenario: Basic case
- **WHEN** user does X
- **THEN** system does Y
```

## Guardrails

- Read both the delta and the main spec before changing anything.
- Never copy a delta file into a main spec as-is; merge its content.
- Keep what the delta does not mention.
- The merge is idempotent: running it twice gives the same result.
- If something is unclear, ask.
