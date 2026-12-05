---
name: vr-spec-archive
description: Archive a finished change - check its tasks and artifacts, make sure its delta specs are merged into the main specs, then move the change directory to .viberigor/changes/archive/. Use when a delivered change should be closed, or when the user asks to archive a change.
license: MIT
---

Archive a completed change.

## Steps

1. **Select the change**

   Use the name given. Otherwise infer it from the conversation, or pick the only active change in `.viberigor/changes/` (ignore `archive/`). If several qualify, ask. Announce "Using change: <name>".

2. **Check the artifacts**

   The change should have `proposal.md` and `tasks.md`, and delta specs under `specs/` unless `change.yaml` sets `skip_specs: true`. `design.md` is optional. In a project using the VibeRigor workflow it should also have `verification.md` and `knowledge.md`. List anything missing and ask whether to proceed.

3. **Check the tasks**

   Count the checkboxes in `tasks.md`: `[x]` in any case or spacing is done, every other marker is unfinished, lines without a checkbox are not counted. If any task is unfinished, show the count and ask whether to proceed.

4. **Fix the archive target**

   The target is `.viberigor/changes/archive/<target-name>`: the change name as-is when it already starts with a `YYYY-MM-DD-` prefix, otherwise today's date prepended. Never stack a second date. If the target already exists, stop before writing anything and suggest renaming the existing archive or this change.

5. **Bring the main specs up to date**

   If the change has delta specs, compare each with its main spec at `.viberigor/specs/<capability-path>/spec.md` and work out what would be applied.

   - A missing main spec is an output of the sync, not proof that nothing is needed. With ADDED requirements, it will be created. With MODIFIED or RENAMED requirements, the capability is blocked: only ADDED can create a spec. With only REMOVED requirements, it is already retired when `change.yaml` declares `retire_capabilities: true`, and blocked otherwise.

   Show one combined summary, then ask:

   - Something is blocked: explain why; offer "archive without syncing" or "cancel".
   - Changes are needed: offer "sync now" (recommended), "archive without syncing" or "cancel".
   - Already in sync: offer "archive now", "sync anyway" or "cancel".

   When syncing, follow `vr-spec-sync` for this change now, in this session, and wait for it to finish; never archive while a sync is still running. If the sync stops or its self-check fails, stop here. Nothing has moved, so the user can fix the problem and start again.

   After a sync, compare again: every capability with a delta must now read as already in sync. If one does not, report the difference and stop.

6. **Move the change**

   Check once more that the target does not exist, then create `.viberigor/changes/archive/` if needed and move the whole change directory to the target. `change.yaml`, `verification.md` and `knowledge.md` move with it.

7. **Summarize**

   ```markdown
   ## Archive Complete

   **Change:** <change-name>
   **Archived to:** .viberigor/changes/archive/<target-name>/
   **Specs:** <"Synced to main specs" only if the post-sync comparison passed; otherwise "No delta specs" or "Sync skipped">

   <"All artifacts present. All tasks complete." or the warnings it was archived with>
   ```

## Guardrails

- Warnings do not block an archive; show them and ask.
- Always run the sync assessment and show its summary before asking, when delta specs exist.
- Never move the change before the sync has finished and been checked.
- Never delete a change; archiving moves it.
