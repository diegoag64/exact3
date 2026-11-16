**Reads inside an action.** Inside an action, a read after an assignment sees
the assigned value: after `count = count + 1`, a later `count` in the same
action reads the new value, and so does a derive that depends on it.
`old(count)` reads the value from before the action started. The action's
assignments are published together when it ends: nothing outside the action
sees a partial update.
