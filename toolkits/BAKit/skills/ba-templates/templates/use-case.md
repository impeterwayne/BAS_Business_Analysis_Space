<!--
USE CASE BLOCK — written inside docs/project-srs.md as section {N} (4, 5, 6…). Sub-sections are {N}.1 … {N}.7.
One Use Case = one complete user goal in one session (see use-case-writer scoping rules), usually several screens.
Language: Vietnamese sentences, English UI / product terms, never "Tiếng Việt (English)".
Style: "Điều kiện / Hành động > Kết quả" everywhere. No meta notes, no Figma node ids, no hex colors, no pixel sizes.
Anchors: UC-local anchors are prefixed with the UC id (uc-{mod}-{nnn}-af-1); BR anchors are global (br-012).
Delete every comment and placeholder in the output.
-->

<a id="uc-{mod}-{nnn}"></a>

## {N}. Use Case: {Tên Use Case ngắn gọn}

| Thuộc tính | Giá trị |
| :--- | :--- |
| Mã UC | `UC-{MOD}-{NNN}` |
| Trigger | {1 câu: hành động / sự kiện bắt đầu Use Case} |
| Pre-condition | {1 câu: điều kiện phải đúng trước khi bắt đầu} |
| Post-condition | {1 câu: trạng thái sau khi hoàn thành} |

### {N}.1 Đặc tả giao diện

<!--
1) Screen grid: 3 images per row, caption under each image. More than 3 screens → another grid table below.
   Every designed state worth showing is its own image (e.g. a bottom sheet opened over a screen). Empty cells for a short last row.
   Screens come from the Figma analysis: BA/figma/{feature}/screens/{NN}-{slug}.png
-->

| <img src="BA/figma/{feature}/screens/{NN}-{slug}.png" width="200"> | <img src="BA/figma/{feature}/screens/{NN}-{slug}.png" width="200"> | <img src="BA/figma/{feature}/screens/{NN}-{slug}.png" width="200"> |
| :---: | :---: | :---: |
| **Hình 1: {Tên màn hình / trạng thái}** | **Hình 2: {Tên màn hình / trạng thái}** | **Hình 3: {Tên màn hình / trạng thái}** |

<!--
2) One single merged element table per Use Case (NO per-image `**Hình N:**` sub-heading above the element table).
   Thành phần = the exact UI label in backticks, then <br>, then the element image exported from Figma
   (BA/figma/{feature}/elements/{screenNN}-{NN}-{slug}.png, height 32).
   Omit element rows for simple self-explanatory popups/dialogs (describe popup buttons/actions in Flows).
   Large containers needing UI detail (e.g. a complex customizer list) get no element image: write "Xem Hình N" instead.
   No element image available (design given only as screenshots) → label only.
   Only interactive elements; never repeat a shared element already described on an earlier screen or earlier Use Case (`Back`, `Gallery`, `Setting`, `Heart icon`, `Bottom Navigation`, `Color Picker`, etc.).
-->

| ID | Thành phần | Loại | Mô tả tương tác |
| :--- | :--- | :--- | :--- |
| 1 | `{Nhãn UI}`<br><img src="BA/figma/{feature}/elements/{screenNN}-{NN}-{slug}.png" height="32"> | {Button / Icon button / Toggle / Text field…} | {Hành động của user} > {Phản hồi trên UI}. |
| 2 | `{Container …}`<br>Xem Hình {N} | {Component} | {Hành động} > {Phản hồi}. |

### {N}.2 User Flow

<!--
Required for every Use Case. Drawn with the user-flow skill: only "user action > what the UI does", flowchart TD, max ~15 nodes (split otherwise).
The render script adds the "Xem ảnh lớn" line under the block; do not write it by hand.
-->

<a id="uf-{mod}-{nnn}"></a>

```mermaid
flowchart TD
    S([{Điểm bắt đầu}]) --> A["{Màn hình}"]
    A -->|"{User action}"| B["{UI phản hồi / màn hình tiếp theo}"]
```

### {N}.3 Basic Flow

<!-- One step = one single Actor (`User` OR `System`, never `User / System`). Never merge user action and system response into one `User` row. Note/References: links on ONE line, comma-separated: [BR-002](#br-002), [AF-1](#uc-{mod}-{nnn}-af-1). Leave empty when nothing to reference. -->

| Step | Actor | Action | Note/References |
| :--- | :--- | :--- | :--- |
| `BF-1` | User | {Hành động của user trên UI}. | [AF-1](#uc-{mod}-{nnn}-af-1) |
| `BF-2` | System | {Hệ thống kiểm tra điều kiện, xử lý dữ liệu và hiển thị màn hình / kết quả}. | [BR-002](#br-002), [EF-1](#uc-{mod}-{nnn}-ef-1) |

### {N}.4 Alternative Flow

<!-- Only when it really exists in the design / decisions; otherwise delete the whole sub-section and renumber nothing. Number multi-step branches `AF-1.1`, `AF-1.2`, ... with the anchor on `AF-1.1`. Omit "Tại BF-X:" prefix. -->

| Step | Actor | Action | Note/References |
| :--- | :--- | :--- | :--- |
| <a id="uc-{mod}-{nnn}-af-1"></a>`AF-1.1` | User | {Hành động rẽ nhánh của user}. | |
| `AF-1.2` | System | {Hệ thống xử lý và hiển thị kết quả hoặc điều hướng quay lại}. | [BR-003](#br-003) |

### {N}.5 Exceptional Flow

<!-- Only when it really exists; otherwise delete the sub-section. Separate `User` trigger and `System` error handling when both appear. -->

| Step | Actor | Action | Note/References |
| :--- | :--- | :--- | :--- |
| <a id="uc-{mod}-{nnn}-ef-1"></a>`EF-1.1` | User | {Hành động nhập / thao tác không hợp lệ của user}. | |
| `EF-1.2` | System | {Điều kiện lỗi} > Hiển thị error state (*"{Nội dung lỗi}"*). | [BR-002](#br-002) |

### {N}.6 Business Rules

<!-- Use Case specific data rules only (validation, min/max, default values, formulas, sorting). ONE rule per row; never stack rules with <br>. No UI clicks or navigation already written in {N}.1–{N}.5. -->

| Rule ID | Tên rule | Mô tả |
| :--- | :--- | :--- |
| <a id="br-{nnn}"></a>`BR-{NNN}` | {Tên rule} | {Điều kiện / Ràng buộc} > {Kết quả}. |

### {N}.7 Activity Diagram

<!--
Only for a LARGE feature: 3+ screens, or several conditional branches, or payment / IAP / subscription / permissions.
Otherwise delete this sub-section. Describes business logic and decisions, not screen navigation.
-->

<a id="act-{mod}-{nnn}"></a>

```mermaid
flowchart TD
    S([Bắt đầu]) --> C{"{Điều kiện}"}
    C -->|Có| A["{Xử lý}"]
    C -->|Không| B["{Xử lý}"]
```
