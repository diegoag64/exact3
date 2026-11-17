# Properties the reset leaves unsaid

LLP 1177.020 §3.1. Compilation reserves a property across hosts, independent of
the compiler process's selected look. `NodeArena::layout_trial_platform_rows`
reads the live starts and reserves the host-dependent structural predicates.
The reset never writes over a binding already in the plan.

| Kernel path | Reset properties read by the start |
|---|---|
| `kernel/src/arena/defaults.rs` | Route-header minimum height; large-title minimum height. Header and title context includes route ownership. |
| `kernel/src/arena/button.rs` | Native tab minimum height and native button measurement. |
| `kernel/src/kernel/intrinsic.rs` | Projected tab-list and radio-group minimum width and height. |
| `kernel/src/arena/alert.rs` | Alert box sizing; grouped message minimum height. |
| `kernel/src/style.rs` | Checkbox, switch, select, date and time box sizing; native tab floor. |
| `kernel/src/control.rs` | Progress box sizing and minimum width; compressible range minimum width. |
| `kernel/src/layout/fields.rs`, `kernel/src/layout.rs` | Native field minimum height and the box sizing used to convert its chrome. |
| `kernel/src/layout/titles.rs` | Large-title floor after text measurement. |
| `kernel/src/rows.rs` | List-row box sizing below authored insets. |
| `kernel/src/segmented.rs` | Segmented-track box sizing. |
| `kernel/src/style/table.rs` | Table box sizing from the element's default style. |
| `kernel/src/arena/control_text.rs`, `kernel/src/arena/text_style.rs` | Live start masks are included; these starts currently own no reset property. |

`kernel/src/kernel/geometry.rs` and `kernel/src/region/tree.rs` assign box sizing
to internal geometry, rather than reading an unsaid row on an authored element.
The box-model calculations in block layout, replaced sizing, text inline boxes,
motion, transforms and shared-style hashing consume resolved values; they are not
platform starts and do not exempt a generic box from the reset.

The fixture reads all 87 tag-table entries, with SVG elements inside an SVG.
Contexts cover tabs, radios, route headers and titles, fields, and a route inside
both a loop and a conditional. Each runs in a separate process for web, neutral,
iOS, Mac, Material and terminal metric columns. These are hostless starts with
real intrinsic-size entry calls and deterministic text, not device captures.
The seeded reset on a projected tab list must still move its floor and fail.
