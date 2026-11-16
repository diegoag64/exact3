# Writing an app in Contract

An app is one file, `app.contract`. Its first component is the app; other
components are used from its view. Indentation (two spaces) is structure. A
comment starts with `//`.

```contract
shape Item
  id: number
  name: string
  done: bool

component App
  state items = [Item(id=1, name="Milk", done=false)]
  state draft = ""
  state nextId = 2
  derive open = items.filter((i) => not i.done).length
  action setDraft(text: string)
    draft = text
  action add
    if draft.trim() != ""
      items = items.concat([Item(id=nextId, name=draft.trim(), done=false)])
      nextId = nextId + 1
      draft = ""
  action toggle(id: number)
    items = items.map((i) => i.id == id ? Item(i, done=not i.done) : i)
  view
    column gap=8 padding=16
      text `${open} open` testId="open"
      row gap=8
        input value=draft change=setDraft placeholder="New item" testId="draft"
        button "Add" press=add testId="add"
      for i in items key=i.id
        row gap=8
          text i.name testId=`name-${i.id}`
          button (i.done ? "Undo" : "Done") press=toggle(i.id) testId=`toggle-${i.id}`
```

## Declarations

- `shape Name` declares a record type, one `field: type` per line. Types are
  `number`, `string`, `bool`, `T[]` (a list), `option<T>`, and shape names.
  A record is built with every field named, `Item(id=1, name="Milk", done=false)`,
  and copied with some replaced, `Item(i, done=true)`. `i.name` reads a field.
- `state name = value` is a piece of the component's state, with its
  initial value. Only actions change state.
- `derive name = expression` is a value computed from state, props and other
  derives. It is always current; it cannot be assigned.
- `action name(param: type, …)` is a list of statements, run when an event
  names it (`press=add`, `press=toggle(i.id)`, `change=setDraft`). An input's
  `change` passes its new text as the action's last argument.
- `fn name(x: number): number = expression` is a pure function.

## Statements, inside an action

- `name = expression` assigns a state.
- `let name = expression` names a value for the statements after it in its block.
- `if condition` with an indented block, then optionally `else` (or `else if …`)
  with another.
- `match option` with `case some(v)` and `case none` blocks.
- `send reply = source(args)` asks the server (see Requests).
- `other(args)` runs another action of the same component, as part of this one.

{{rule}}

An action is all or nothing: if any statement fails (a division by zero, for
example), none of its assignments lands.

## Expressions

Numbers, `"strings"`, template strings `` `Total: ${n}` ``, `true`, `false`,
lists `[1, 2]`, `some(x)` and `none`. Operators: `+ - * / %`, `== != < <= > >=`,
`and`, `or`, `not`, and `condition ? a : b`. `+` also joins strings. Options
are read with `match x { case some(v) => v, case none => 0 }`.

Functions and methods: `xs.length`, `xs.at(i)` (an option), `xs.slice(a, b)`,
`xs.concat(ys)`, `xs.filter((x) => …)`, `xs.map((x, i) => …)`,
`xs.indexOf(x)` (`-1` if absent), `xs.includes(x)`, `xs.join(", ")`,
`sortBy(xs, (x) => key)`, `first(xs)`, `sum(numbers)`, `range(n)`;
`s.trim()`, `s.includes(t)`, `s.slice(a, b)`, `s.toUpperCase()`,
`s.toLowerCase()`, `s.startsWith(t)`, `s.split(",")`, `parseNumber(s)` (an
option: `none` unless `s` is a number); `min(a, b)`, `max(a, b)`, `round(n)`,
`floor(n)`, `n.toFixed(2)`, `n.toString()`.

## The view

`view` holds one tree of elements. Each line is an element with its
attributes; indented lines under it are its children.

- `column` and `row` stack their children; `gap=8`, `padding=16`.
- `text value` shows a string; a number is shown with `` `${n}` ``.
- `button "Label" press=action` (or a `text` child instead of the label);
  `disabled=condition`.
- `input value=state change=action placeholder="…"` is a text field.
- `if condition` / `else` choose children; `for x in list key=x.id` repeats
  them, with a key that identifies each item.
- `testId="name"` names an element for tests. Every element a brief names
  must carry exactly that `testId`, and a `text` must show exactly the text
  the brief asks for.

## Components

A component used from a view receives `props`, has its own state, and can
call an action the user passes in:

```contract
component Stepper
  props
    label: string
    onChange: action
  state n = 0
  action bump
    n = n + 1
    onChange(label)
  view
    row
      text `${label}: ${n}` testId=`value-${label}`
      button "+" press=bump testId=`bump-${label}`
```

Used as `Stepper(label="Tea", onChange=noteChange)`; each use has its own `n`.
A prop of type `action` is called like an action, with arguments for the
user's action's parameters.

## Requests

The server is reached through a `mutation`, whose answer has a declared shape:

```contract
shape Reply
  ok: bool
  message: string

component App
  mutation saved as shape Reply then afterSave
  action save
    send saved = saveNote(text)
  action afterSave
    match saved
      case some(r)
        status = r.ok ? "Saved" : r.message
      case none
        status = ""
```

`saved` is `none` until the answer arrives, then `some(reply)`. The action
named by `then` runs when the answer has arrived.

## Screens

Screens are routes. A `routes` declaration names each screen and its path;
its name (`nav` here) is a state holding the stack of open screens:

```contract
routes nav
  home "/"
  book "/book/:id"
```

`top(nav)` is the screen showing: `top(nav).name` is `"home"` or `"book"`,
and `top(nav).params.id` is the `:id` of its path, a string. In an action,
`nav = push(nav, path("book", id))` opens a screen on top (a fixed one is
`push(nav, "/")`), `nav = replace(nav, …)` opens one in place of the top one,
and `nav = back(nav)` returns to the one below. The view shows a screen with `if top(nav).name == "home"` and `else`.

## Timers

`task name mount` with `every(ms, action)` or `after(ms, action)` under it
runs an action on a clock.
