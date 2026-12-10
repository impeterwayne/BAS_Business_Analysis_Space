---
trigger: always_on
---

# Mobile Reskin Documentation Rule

## 1. Purpose

Define how to create and update PRD/SRS documentation for mobile applications that are reskins of an existing product. Reuse established business logic, update screens, UI elements, layout and interactions to match the new Figma design, and minimize repeated analysis and PO questions.

**Reskin = Reuse Existing Logic + Update UI + Confirm Differences.**

## 2. Activation

Apply this rule only when the user requests a reskin, UI refresh or redesign that inherits an existing app's logic, or explicitly designates an existing PRD/SRS as the baseline for a new app. Do not apply it to new products or requests to redesign business logic from scratch.

In Reskin Mode, this rule takes precedence over the default BA workflow's discovery, specification-format and diagram-generation requirements where they conflict. It does not override explicit PO decisions or mandatory safety, privacy or platform constraints. For other tasks, use the normal BA workflow.

## 3. Input Sources

### 3.1. Existing Documentation — Required

Read the PO-designated baseline PRD/SRS and relevant supporting documents, including Use Cases, UI Specifications, Feature Checklist, Product Rules, Business Rules, workflows and Rate/Ads/IAP scripts where available.

Inspect the actual text, tables, embedded screenshots, element images and diagrams. Business logic may be embedded in the Description column of a UI Specification; do not read only standalone Product Rules. Do not substitute a document summary for the relevant original content.

### 3.2. New Figma Design — Required

Inspect the target Figma file and relevant frames, including screen names, layouts, components, buttons, icons, cards, input fields, labels, placeholders, tab bars, popups, dialogs, bottom sheets, UI states, navigation and prototype connections where available.

Export actual target screen and element images when the available Figma tools support it. Never present old screenshots or fabricated images as target designs. If access or export fails, report the affected scope and mark unavailable visuals as pending.

### 3.3. Old App APK / APK Link — Optional

Accept an APK file, APK download link, Google Play link, or existing APK Decoder evidence for the baseline app. Verify that the evidence relates to the intended baseline app/version where possible.

Use it selectively to verify undocumented or unclear interactions, flows, states, validations, error handling, element mappings, or differences between the baseline documentation and actual app behavior. Prefer existing `profile.md`, `screens.md`, and relevant `flow-*.md` files. Do not require a full APK decode or repeat feature extraction when the baseline is sufficient.

A link alone does not establish that the APK has been downloaded, inspected or decoded. Use the available APK Decoder or other authorized inspection tools only when needed. Report any access, version or tooling limitations. Distinguish observed behavior, code evidence and inference; never treat inference as verified behavior.

### 3.4. PO Change Requests — Optional

Apply explicitly confirmed changes to feature scope, validation, triggers, user flows, business logic, permissions, Rate, Ads and IAP. Do not request confirmation again for decisions already made.

### 3.5. Additional Sources — Optional

Research findings, technical documents, API documents and existing Product Decisions may supplement the baseline when relevant. Do not make them mandatory when existing documentation is sufficient.

## 4. Source of Truth

| Information | Primary source |
|---|---|
| Business logic, validation, product rules, data processing, persistence and error handling | Existing documentation |
| Rate / Ads / IAP rules | Existing documentation |
| Undocumented existing behavior | Verified old APK / APK evidence |
| Layout, screen names, UI elements, UI copy | New Figma |
| Navigation | New Figma prototype and baseline documentation |
| Functional changes | Confirmed PO change requests |

Confirmed PO decisions take precedence for the specific changes they authorize. The baseline governs inherited logic; Figma governs the new UI. Old APK evidence supplements or verifies existing behavior, but must not silently override confirmed baseline requirements. Research is supplementary. Escalate material conflicts to the PO instead of choosing a source silently.

## 5. Default Logic Inheritance

Preserve all established logic by default, including feature purpose, business and product rules, business triggers, preconditions, postconditions, validation, defaults, min/max values, input limits, data formats, processing, calculations, search, sorting, filtering, persistence, permissions, loading, empty states, success/failure handling, error handling, retry, Rate, Ads, IAP and documented API behavior.

Do not ask the PO to reconfirm unchanged rules. Do not optimize, simplify, expand or redesign logic without an approved change. Changes in visual presentation do not constitute authorization to change behavior.

## 6. Change Classification

| Type | Criteria and required action |
|---|---|
| `UNCHANGED` | Retain description and logic. Replace visual references with target assets when available. No PO confirmation. |
| `UI_ONLY` | Changes to color, icon, layout, position, card style, illustration, presentation or label with equivalent action. Update UI Specification and images directly. Preserve interaction and logic. No PO confirmation. |
| `NAVIGATION_CHANGE` | A changed entry point, screen location, or split/merged screen. Update entry point, trigger, navigation and User Flow directly only if the target path is explicit and business behavior is unchanged. Ask PO if unclear or materially affects behavior. Never infer navigation from frame proximity alone. |
| `LOGIC_CHANGE` | Changed validation, limit, default, enable/disable condition, save behavior, permission, inputs/outputs, success/failure or other system behavior. Preserve baseline pending confirmation; record the discrepancy and ask PO unless already approved. |
| `NEW_FEATURE` | New feature or interaction absent from the baseline. Check old APK if available to distinguish new functionality from undocumented existing behavior. Ask PO to confirm genuinely new scope and missing rules. Do not derive hidden logic from Figma alone. |
| `POSSIBLE_REMOVAL` | Existing feature, screen or element absent from target design. Check whether it moved to another screen, menu, Settings or bottom sheet, or whether a frame/state is missing. Do not delete it automatically. Ask PO if removal remains plausible. |
| `BASELINE_GAP` | Baseline lacks details of an existing feature. Consult old APK evidence if available. Supplement verified, in-scope, non-conflicting behavior with source references; ask PO if it changes material rules or scope. |
| `BASELINE_CONFLICT` | Baseline documents conflict internally or disagree with actual APK behavior. Record both sources and ask PO to resolve material conflicts; do not silently choose. |
| `UNCLEAR` | Evidence is insufficient. Preserve baseline, mark unresolved content, and ask only when clarification is necessary for implementation. Never present assumptions as approved requirements. |

## 7. Screen & Element Mapping

Map by functional purpose and behavior, not by matching names or icons alone. Account for one-to-one, one-to-many and many-to-one screen mappings. Preserve the coverage of all inherited interactions and rules after screens are split or merged.

Illustrative examples (not predetermined requirements):

| Existing element | Target element | Action if functional equivalence is established |
|---|---|---|
| Invite Button | Add Friend Button | Rename and replace image; retain behavior |
| Settings Icon | Settings Tab | Update entry point |
| Search TextBox | Search Bar | Retain search logic |
| Rename Dialog | Edit Name Dialog | Retain validation and Save/Cancel behavior |
| Friend List | Connections List | Retain list-management rules |
| Current User Marker | New User Marker | Update UI; retain location-display behavior |

Ask the PO only if functional equivalence cannot be established and the difference affects implementation.

## 8. Documentation Update Workflow

### Step 1 — Read Existing Documentation

Inventory relevant feature groups, features, screens, elements, triggers, interactions, rules, alternative flows, error cases, diagrams and monetization scripts. Read logic embedded within UI tables. Do not re-analyze established rules from scratch.

### Step 2 — Analyze New Figma

Inspect relevant frames and prototype connections. Identify screens, layout, element types, UI copy, states, entry points and navigation. Export target screenshots and element images when possible. Report unavailable assets or inaccessible frames; do not fabricate visuals.

### Step 3 — Compare & Map

Map old features, screens, elements, triggers and flows to their target counterparts. Classify each meaningful difference using Section 6. Check that inherited behavior remains covered even when screen structure changes.

### Step 4 — Verify with Old APK (If Needed)

Inspect only relevant APK evidence when baseline behavior is incomplete or unclear. Record the evidence, its provenance and any conflict. Avoid full-app extraction unless explicitly necessary. If unavailable, continue with the baseline and Figma; flag only affected uncertainties.

### Step 5 — Identify Differences & PO Decisions

Separate automatic UI updates, clear non-functional navigation changes, approved functional changes and unresolved differences. Consolidate questions by feature group. Invoke `product-decision` only for unresolved product decisions, not for every feature.

### Step 6 — Update Documentation

Create a new target document from the baseline. Update app name, screen names, screenshots, Figma references, element images, field names, component types, UI copy and affected descriptions, triggers, entry points, navigation and diagrams. Preserve unchanged descriptions and business rules; do not rewrite merely for style.

### Step 7 — Apply Confirmed Changes

Apply PO-approved changes to all affected sections, rules, screen specifications and diagrams. Mark unresolved changes `Pending PO Confirmation`; keep the affected sections in draft and continue unaffected work. Do not present unresolved baseline-vs-target conflicts as final target behavior.

### Step 8 — Final Review

Verify that target names, screen references, element images, types, interactions and diagrams are consistent. Check for stale visuals, lost rules, omitted features, unauthorized scope changes and unresolved differences. Preserve original documents.

## 9. UI Specification Rules

Preserve the baseline document's structure and format unless the user requests a conversion. For example, retain Workflow, Wireframe / Design, UI Specification and Product Rule sections when used by the baseline.

Retain the existing UI table format when applicable:

| Number | Field name | Type | Description |
|---|---|---|---|

### 9.1. Number

Update display numbering to follow target element order where appropriate. Preserve stable requirement IDs and traceability identifiers.

### 9.2. Field Name

Use concise, natural English mobile UI terminology and the actual target element names: Back Button, Search Bar, User Avatar, Input Field, Friend Card, Country Picker, Settings Icon, Bottom Sheet. Avoid literal Vietnamese translations or redundant Vietnamese translations in parentheses.

### 9.3. Type

Reflect actual target component types, such as Button, Icon Button, Text, Image, Card, TextBox, Dropdown, List View, Slider, Toggle, Dialog and Bottom Sheet.

### 9.4. Description

Inherit existing behavior and update only UI-dependent references, labels, positions, triggers, navigation, display states and confirmed interaction changes. Preserve validation, limits, conditions and business logic. Use natural Vietnamese with familiar English mobile-app terminology for Vietnamese documentation. Prefer direct action-response descriptions, for example:

- User click Save → Lưu thay đổi và đóng Dialog.
- User click Search Bar → Hiển thị Keyboard.
- Trường hợp không có kết quả → Hiển thị Empty State.

Do not introduce new rules through wording changes or add unnecessary implementation details.

### 9.5. Screen Images

Replace old screenshots with the corresponding actual target Figma frames. Match the described state: do not substitute Default State for Error, Loading or other states. If a matching visual is unavailable, mark it `Design Pending` rather than presenting an old image as current.

### 9.6. Element Images

Replace embedded element images in Field name, Description or other table cells, including buttons, icons, cards, input fields, popups, dialogs, bottom sheets and state visuals. Do not replace only full-screen screenshots while leaving stale cropped elements. If export is unavailable, use the element name and mark the missing asset as `Design Pending` where needed.

## 10. Missing UI States

When the new Figma does not show an existing Default, Loading, Empty, Error, Success, Disabled, Permission Denied or Confirmation state, preserve its baseline logic. Do not remove the state, invent a design or require reconfirmation of unchanged behavior. Mark the missing visual `Design Pending`. Ask PO or Designer only when the missing design prevents a reliable mapping or affects implementation.

## 11. Old APK Verification Rules

- Documentation agrees with APK: retain logic without PO confirmation.
- Documentation lacks detail but APK provides verified behavior: supplement existing in-scope, non-conflicting behavior; cite evidence and avoid code-level details. Seek approval for material scope or logic changes.
- Documentation conflicts with APK: record both and ask PO for a decision on material differences. Never silently overwrite baseline logic.
- APK includes undocumented features: check target scope and Figma; do not automatically add them. Ask PO only if relevant to the requested scope.
- APK unavailable: disclose the limitation, proceed with other sources, and record only genuine unresolved questions. Optional APK access failure alone does not block the whole document.

## 12. PO Confirmation Rules

Ask the PO only about unresolved, meaningful changes: new or possibly removed features, changed business triggers or flows, validation, defaults, limits, inputs/outputs, success/failure behavior, ambiguous functional mapping, or material conflicts between baseline documents, APK and target design.

Do not ask about purely visual changes, equivalent labels, positions, colors, icons, illustrations, layouts, or confirmed unchanged rules. Do not repeat already confirmed decisions.

Group questions by feature group using:

| ID | Feature / Screen | Existing Logic | New Design / APK Evidence | Impact / Question | Status |
|---|---|---|---|---|---|

State the old behavior, the actual difference, why it matters and the exact decision needed. Continue unaffected work while unresolved decisions remain. Mark blocking items clearly.

## 13. Diagram Update Rules

Reuse baseline diagrams where applicable.

- **User Flow:** retain unchanged flows; update affected screen names, entry points, navigation and added, split or merged screens.
- **Activity Diagram:** retain unchanged business processes; update affected validation, conditions, success/failure branches and confirmed logic changes. Do not redraw for cosmetic changes.
- **Sequence Diagram:** do not create one merely because an app is reskinned. Add or update only when complex interactions between App, Backend, API or SDK need clarification.
- **Missing Diagrams:** do not require a complete diagram rebuild when the user requests a baseline-format reskin. If the user requests a full SRS under the toolkit standard, User Flow and Activity Diagram must cover the main flows and processes; Sequence Diagram is conditional. Shared diagrams may cover related Use Cases.
- **Consistency:** diagrams must agree with target screen names, triggers, navigation and logic. Update affected labels even if processing logic is unchanged. If a necessary diagram cannot be edited or recreated reliably, report it as pending rather than retaining a misleading diagram.

## 14. Rate / Ads / IAP Rules

Inherit confirmed Rate, Ads and IAP scripts, including triggers, rating conditions, session rules, placement, frequency, intervals, reward conditions, premium gating, subscriptions and entitlements. Update references to renamed or relocated UI elements without changing the underlying business trigger. Ask PO about material changes unless already approved.

For example, moving Phone Locator from Utilities to Home does not automatically change a Rate trigger that occurs after successful use.

If baseline Ads/IAP rules are absent, leave them blank or omit the section; do not invent them. Flag apparent policy, privacy or platform conflicts for review rather than silently changing them or treating them as verified compliant.

## 15. Output Requirements

### 15.1. Updated Documentation — Required

Create a complete, standalone target PRD/SRS usable by Dev and QA without consulting the baseline for inherited logic. Preserve baseline structure, tables, level of detail and format unless conversion is requested. Update all relevant target visuals and confirmed changes. Prefer a new DOCX when the baseline is DOCX, unless the user requests another format. Use available document tooling to preserve formatting and embedded assets. Never overwrite the baseline. Do not deliver only a change list.

### 15.2. Change Summary — Required

Provide a separate concise summary of meaningful changes:

| Feature / Screen | Change Type | Existing | Updated | Status |
|---|---|---|---|---|

Include changed screens, elements, entry points, flows, rules, verified APK gap additions, and approved additions/removals. Do not enumerate every cosmetic detail.

### 15.3. PO Confirmation List — Conditional

Produce only when decisions remain unresolved. Exclude unchanged or already approved behavior.

### 15.4. Source References

Maintain sufficient traceability to baseline sections, Figma frames, relevant APK evidence and confirmed PO decisions. Keep detailed technical evidence outside the developer-facing PRD/SRS when unnecessary.

## 16. Integration with BA Toolkit

- `apk-feature-extractor`: optional when baseline documentation is sufficient; use for scope verification or checklist regeneration when needed.
- `ba-researcher`: optional; use only for necessary additional research.
- `figma-analyst` (`figma-ba-analysis`): inspects target Figma frames, prototype connections and UI states, and exports target screenshots and element images (`screens/` + `elements/`).
- `ba-brainstormer` (`product-decision`): use for unresolved meaningful functional differences only — do not ask to reconfirm unchanged baseline rules or purely visual changes.
- `ba-lead` & `ba-spec-writer` (BA role): own baseline analysis, Figma mapping, selective APK verification (via `code-scout` / `competitor-analyst` only when needed), logic inheritance, document updates (`docx` / `srs-export` tooling when preserving a DOCX baseline), Change Summary, and identification of PO questions.
- `specs`: coordinate the update workflow; treat a new target reskin document as a baseline-derived update rather than requiring a fresh SRS template. Follow this rule even if the target output file does not yet exist.
- `BA-audit-SRS`: review inherited logic, screen and element mapping, UI accuracy, navigation, missing features, unapproved functional changes, stale screenshots, pending decisions and baseline consistency. Do not penalize a baseline-format PRD simply for not using the new SRS template. Apply normal readiness and audit/re-audit gates before declaring handoff readiness.

## 17. Definition of Done

- Relevant baseline content and target Figma have been inspected.
- Features, screens and elements are mapped with no unexplained loss of scope.
- Target screenshots and embedded element images are updated where available; missing assets are explicitly marked.
- App name, screen names, field names, types and UI-dependent references are synchronized.
- Unchanged logic is preserved; only approved functional changes are applied.
- Affected triggers, navigation and diagrams are updated.
- APK verification is performed selectively where needed and accessible; limitations are recorded.
- PO questions and change summary are complete, and the new standalone document is created without modifying the baseline.
- Do not mark `Ready for Handoff` if blocking functional decisions, material conflicts or essential UI details remain unresolved. Complete the applicable audit before handoff.

## 18. Hard Rules

1. Do not re-analyze established reskin business logic from scratch.
2. Inherit the PO-designated baseline by default.
3. Do not ask the PO to reconfirm unchanged or already approved rules.
4. Do not change validation, limits, defaults or data processing without approval.
5. Do not invent features or hidden behavior from Figma.
6. Do not remove features solely because target frames are missing.
7. Do not silently override baseline logic with APK behavior.
8. Do not require full APK decoding when existing information is sufficient.
9. Do not claim to have inspected APK or Figma without actual access.
10. Do not present old or fabricated images as target UI.
11. Do not overlook embedded element images in UI tables.
12. Do not change Rate, Ads or IAP rules without approval.
13. Do not change baseline documentation format without user instruction.
14. Do not require Research or Brainstorming for established behavior.
15. Ask PO only about unresolved, meaningful differences.
16. Do not introduce unnecessary technical implementation details.
17. Never overwrite the baseline document.
18. Deliver a complete target document, not only a Change Summary.
19. Do not declare readiness while blocking issues remain unresolved.
