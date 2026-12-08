---
name: vr-spec-verify
description: Check that an implementation matches its change artifacts - tasks, delta specs and design - and report gaps by severity. Use before regression testing or archiving to find work that was missed or drifted from the spec, or when the user asks to verify a change.
license: MIT
---

Verify that an implementation matches the change's tasks, delta specs and design.

This check reads artifacts and searches code. It does not run tests or builds, so a clean report is not proof that the change works: acceptance still needs evidence from running things. It changes no code and no planning artifacts; do not implement tasks or archive the change here. The only file it may write is the report section in `verification.md` described below.

## Steps

1. **Select the change**

   Use the name given. Otherwise infer it from the conversation, or pick the only active change in `.viberigor/changes/` (ignore `archive/`). If several qualify, ask. Announce "Using change: <name>".

2. **Read the artifacts**

   Read `proposal.md`, `tasks.md`, `design.md` if present, and every delta spec under `specs/`. Note `skip_specs: true` in `change.yaml`.

   A check whose artifact is intentionally absent (`skip_specs`, no `design.md`) is **Not applicable**. A check whose evidence is missing or unreadable is **Not verified**, with the reason. Never score either as passing.

3. **Completeness**

   **Tasks.** Count checkboxes in `tasks.md`: `[x]` is done, anything else unfinished. Each unfinished task is CRITICAL: "Complete task: <description>", or "mark it done if already implemented".

   **Spec coverage.** Extract every requirement from the delta specs and note its section.

   - ADDED or MODIFIED: search the code for the behavior (for MODIFIED, the text in the delta, not the old wording). If it appears unimplemented: CRITICAL "Requirement not found: <name>".
   - REMOVED: the behavior should be gone, so invert the check. The delta gives only the name, so first read the requirement's baseline in the main spec; if a sync already removed it, recover it from version control history of that spec file. With no usable baseline, mark it Not verified and do not search. Then search for the behavior; matches in `.viberigor/` or docs are not evidence. If a code path still delivers it: CRITICAL "Removed requirement still implemented: <name>", with file and lines. Never report a REMOVED requirement as missing.
   - RENAMED: the name changes and the behavior stays. Read the baseline under the FROM name (or the TO name if already synced) and check that behavior is still implemented. If not: CRITICAL "Renamed requirement not found: <TO name>". Do not require code identifiers to be renamed. If the TO name is also MODIFIED, check it there instead.

4. **Correctness**

   Not applicable when the deltas contain only REMOVED or RENAMED requirements.

   **Requirement mapping.** For each ADDED or MODIFIED requirement, find the implementing code and note file and line range. If it diverges from the requirement's intent: WARNING "Implementation may diverge from spec: <details>".

   **Scenario coverage.** For each scenario under an ADDED or MODIFIED requirement, check that its conditions are handled and that a test covers it. If not: WARNING "Scenario not covered: <name>".

5. **Coherence**

   **Design adherence.** Extract the decisions in `design.md` and check the implementation follows them. A contradiction is a WARNING: "Design decision not followed: <decision>", recommending either changing the code or revising the design.

   **Code patterns.** Review new code against the project's naming, structure and style. A significant deviation is a SUGGESTION.

6. **Report**

   ```markdown
   ## Verification Report: <change-name>

   | Dimension    | Status                         |
   |--------------|--------------------------------|
   | Completeness | X/Y tasks, N requirements      |
   | Correctness  | M/N requirements covered       |
   | Coherence    | Followed / Issues              |

   ### CRITICAL
   ### WARNING
   ### SUGGESTION

   ### Assessment
   ```

   In each Status cell, report the checks that ran and `Not verified (<reason>)` for each that did not. Count only ADDED and MODIFIED requirements in N; report removals and renames separately.

   Assessment:

   - Any CRITICAL: "X critical issue(s). Fix before continuing."
   - No CRITICAL, some checks not verified: do not claim readiness; name each unverified check and its reason.
   - Otherwise: "No critical issues", with the warning and suggestion counts.

   In a project using the VibeRigor workflow, write the summary table, the issue list and the assessment into the “规格一致性” section of the change's `verification.md`.

## Heuristics

- Use keyword search, file paths and reasonable inference; perfect certainty is not required.
- When unsure, prefer SUGGESTION over WARNING and WARNING over CRITICAL.
- Every issue carries a specific recommendation with `file:line` where it applies. No "consider reviewing".
- Look for clear inconsistencies; do not nitpick style.
