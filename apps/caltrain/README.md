# Caltrain

The app shows departures, a station picker, search, nearby stations and a line map.
Its authored views, data source, module entry, manifest and tests form a compiler
and runner corpus. The per-host adapters return with their hosts.

The departures are at `/`, the picker at `/stations`, and the bundled iframe at
`/web-deck`. Each URL opens directly.

From the repository root:

```sh
cargo run -p contract -- build apps/caltrain/app.contract -o target/caltrain.plan
cargo test -p caltrain -p caltrain-data
```

`app.contract` owns the views and routes. `app.test.contract` keeps the authored
Contract tests; `tests/` checks compilation, baking, plan round trips and runner
behavior. Browser tests and per-host adapters return with their hosts. `data/`
implements the Rust data source. `logic/src/lib.rs` keeps the module entry; its
crate awaits the web logic ABI. `widget.contract`, `watch.contract` and
`activities.contract` keep the authored platform entries for their returning
hosts. `app.json` keeps their declarations.
