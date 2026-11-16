Build a form that checks what is typed.

- Two text fields, `email` and `age`, and a button `save`.
- An email is valid when it contains `@`. An age is valid when it is a whole
  number from 13 to 120.
- Nothing is checked until the first press of `save`. From then on, the
  errors follow what is typed:
  - `email-error` shows `Enter an email address` while the email is invalid;
  - `age-error` shows `Enter an age from 13 to 120` while the age is invalid;
  - each is empty while its field is valid, and both are empty before the
    first press of `save`.
- On a press of `save`:
  - if both are valid, `result` shows `Saved <email>, <age>`, both fields are
    cleared, and the form starts over: no errors show until the next press
    of `save`;
  - otherwise `result` shows `Fix 2 errors` or `Fix 1 error`.
- `result` is empty at first.
