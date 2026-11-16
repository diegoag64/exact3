**Reads inside an action.** Every read inside an action sees the state as it
was when the action started, including a derive; assignments take effect
together when it ends. Reading a name after assigning it is a build error.
Bind the value with `let` before the assignment and use the binding: for the
new value, `let next = count + 1; count = next; label = "n=" + next`; for the
old value, `let was = count; count = count + 1; label = "n=" + was`.
