This app keeps a list of expenses. It starts with one expense of 12. An
amount typed in `entry` is added to the list by `add`; `list` shows the
amounts with two decimals, joined by `, `; `total` shows `Total: ` and their
sum with two decimals; `remove-last` removes the last expense; `message`
explains a refused entry and is empty otherwise.

```contract
component App
  state amounts = [12]
  state entry = ""
  state message = ""
  derive total = sum(amounts.slice(1))
  action setEntry(text: string)
    entry = text
  action add
    match parseNumber(entry)
      case some(n)
        amounts = amounts.concat([n])
        entry = ""
        message = ""
      case none
        message = "Enter an amount above 0"
  action removeLast
    amounts = amounts.slice(1)
  view
    column gap=8 padding=16
      input value=entry change=setEntry placeholder="Amount" testId="entry"
      row gap=8
        button "Add" press=add testId="add"
        button "Remove last" press=removeLast testId="remove-last"
      text message testId="message"
      text amounts.map((a) => a.toFixed(2)).join(", ") testId="list"
      text `Total: ${total.toFixed(2)}` testId="total"
```

Its users report three bugs:

1. The total leaves out the first expense.
2. `remove-last` removes the first expense instead of the last.
3. An amount of 0 or below is added to the list. It should be refused like
   text that is not a number: nothing is added and `message` shows
   `Enter an amount above 0`.

Fix the three bugs and change nothing else.
