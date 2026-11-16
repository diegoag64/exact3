Build a sign-up screen that handles a refusal from the server.

- A text field `name` and a button `register`.
- Pressing `register` sends exactly the typed text to the server, with the
  request `register(name)`. The server answers with this shape, which you
  declare as written:

  ```contract
  shape Reply
    ok: bool
    message: string
  ```

- While the answer is awaited, `status` shows `Checking…`. It is empty at first.
- When the answer arrives:
  - if `ok` is true, `status` shows `Welcome, <name>!`, with the name that
    was sent, and the field `name` and the button `register` are no longer
    shown;
  - if `ok` is false, `status` shows `Could not register: <message>`, with
    the server's message, and the field and the button stay, so that another
    name can be tried.
- `attempts` shows `Attempts: N`, the number of presses of `register` so far.
