## Layout defaults

Boxes use `box-sizing: content-box`. A written width or height excludes padding
and borders. Flex and grid items retain their automatic minimum size. A wrapper
around scrolling content may therefore stay as large as that content.
Use `box-sizing="border-box"` when a written size must include padding and borders.
Use `min-height=0` on a flexible wrapper that must shrink around a scroller.
Use `min-width=0` on a flexible wrapper that must shrink beside another item.
A wrapping row may need `flex=1 min-width=0 flex-wrap="wrap"`.
Text keeps its longest unbreakable word as its minimum. Platform controls,
headers, titles, tab lists and radio groups keep their platform floors unless
you write the corresponding property yourself.

