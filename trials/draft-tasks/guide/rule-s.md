**Reads inside an action.** Every read inside an action sees the state as it
was when the action started; the action's assignments take effect together
when it ends. After `count = count + 1`, a later `count` in the same action
still reads the value from before the action, and so does a derive that
depends on it. To use a new value later in the same action, bind it first:
`let next = count + 1`, `count = next`, then read `next`.
