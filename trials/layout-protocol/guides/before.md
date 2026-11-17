# Building a screen

Work in `app/`. Read `app.json` and the brief before editing `app.contract`.
Keep the supplied app identity and build settings. The tools in `tools/` are
prebuilt. Build the app, inspect its shown tree and accessibility tree, and
compare screenshots with the reference. Submit when the screen meets the brief.

Contract uses indentation. Declare state and actions before `view`:

```contract
component App
  state count = 0
  action add
    count = count + 1
  view
    column gap=12 padding=16
      text "A screen" role="heading" aria-level=1
      button press=add
        text `Count ${count}`
```

Use `view` for a block, `row` for a flex row, `column` for a flex column,
`display="grid"` for a grid, and `scroll` for scrolling content. `hstack` and
`vstack` mean row and column; `zstack` puts children in one grid cell; `spacer`
is a flexible empty view. CSS attributes use their CSS names. Numeric lengths
are pixels; quote percentages and CSS expressions. Set `testId` on the elements
the brief names. Images use `image "path"`. Give controls accessible names.

