---
description: Create or update PRD/SRS documentation for a mobile app reskin from a PO-designated baseline document and new Figma design (mobile-reskin-docs rule)
---

Run Reskin Mode documentation update.

**Input**: `/ba-reskin <baseline-doc-path> <figma-url | node-ids> [feature-or-app-slug] [apk-or-competitor-dir]`
Examples: `/ba-reskin docs/baseline-prd.docx https://www.figma.com/design/AbC123/App?node-id=2-61 my-reskin-app`,
`/ba-reskin docs/legacy-srs.md https://www.figma.com/design/AbC123/App my-reskin-app docs/BA/competitor/old-app`

**You are the orchestrator for this command** — act as `ba-lead` (`.agents/agents/ba-lead.md`) and enforce `.agents/rules/mobile-reskin-docs.md` throughout. In Reskin Mode, `mobile-reskin-docs` takes precedence over the default `ba-workflow` discovery, specification-format and diagram-generation rules where they conflict.

**Reskin = Reuse Existing Logic + Update UI + Confirm Differences.**

**Steps**

1. **Resolve inputs.**
   - **Baseline document (required):** locate the PO-designated baseline PRD/SRS (`.docx`, `.md`, `.pdf`, etc.) and any supporting docs (Use Cases, UI Specs, Feature Checklist, Product/Business Rules, Rate/Ads/IAP scripts). Never overwrite the baseline.
   - **New Figma design (required):** resolve the Figma URL / node IDs (or fallback to `.agents/config/ba-project-config.md`). Remind the user once that Figma Desktop must have the file open with the `figma-mcp-android` plugin running.
   - **Old app APK / APK evidence (optional):** check for existing `docs/BA/competitor/<app-slug>/` (`profile.md`, `screens.md`, `flow-*.md`) or an APK / decoded `jadx_src` path. Use selectively to verify undocumented or conflicting behavior — do not require a full APK decode when the baseline is sufficient.
   - **Confirmed PO change requests (optional):** collect any changes already approved by the PO so they are applied directly without re-asking.

2. **Inspect baseline & target Figma.**
   - Read the baseline's actual text, tables, embedded screenshots, element images, diagrams, and logic embedded inside UI specification `Description` columns (`ba-spec-writer` with `docx` / `pdf` / `document-extraction` as needed).
   - Dispatch `figma-analyst` (one at a time) to inspect target frames, prototype connections, UI copy and states, and export target screenshots (`screens/`) and element images (`elements/`). Never present old or fabricated visuals as target UI; mark unavailable visuals `Design Pending`.

3. **Compare, map & verify selectively.**
   - Map features, screens (1:1, 1:N, N:1), elements, triggers and flows by functional purpose and classify meaningful differences per `mobile-reskin-docs` §6 (`UNCHANGED`, `UI_ONLY`, `NAVIGATION_CHANGE`, `LOGIC_CHANGE`, `NEW_FEATURE`, `POSSIBLE_REMOVAL`, `BASELINE_GAP`, `BASELINE_CONFLICT`, `UNCLEAR`).
   - Only when baseline behavior is incomplete or unclear, dispatch `code-scout` / `competitor-analyst` selectively to verify relevant APK evidence.

4. **PO confirmation gate (unresolved meaningful differences only).**
   - Apply `UNCHANGED`, `UI_ONLY`, clear non-functional `NAVIGATION_CHANGE`, and already-approved changes directly without asking the PO.
   - Dispatch `ba-brainstormer` (`product-decision`) **only** when unresolved meaningful differences exist (`LOGIC_CHANGE`, genuinely `NEW_FEATURE`, `POSSIBLE_REMOVAL`, ambiguous mapping, or material `BASELINE_CONFLICT`). Group questions by feature group using the `mobile-reskin-docs` §12 table (`ID | Feature / Screen | Existing Logic | New Design / APK Evidence | Impact / Question | Status`).
   - Continue updating unaffected sections while unresolved decisions remain; mark unresolved sections `Pending PO Confirmation`.

5. **Produce standalone target deliverables (`ba-spec-writer`).**
   - **Updated Documentation (required):** create a **new, standalone** target PRD/SRS from the baseline (prefer a new `.docx` when the baseline is `.docx` unless another format is requested; preserve baseline structure, tables and format unless conversion is requested). Update app/screen/field names, types, UI-dependent references, screenshots, embedded element images, and affected diagrams; preserve unchanged logic and Rate/Ads/IAP rules. Never overwrite the baseline.
   - **Change Summary (required):** concise table (`Feature / Screen | Change Type | Existing | Updated | Status`).
   - **PO Confirmation List (conditional):** only when decisions remain unresolved.

6. **Verify & review.**
   - Verify no stale screenshots or stale cropped element images remain, no inherited logic was silently dropped or altered, and the baseline document was untouched.
   - Run `/ba-review` (`BA-audit-SRS` in Reskin Mode) before declaring `Ready for Handoff`. Do not declare readiness while blocking issues remain unresolved.
