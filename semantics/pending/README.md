# Pending cases

Reduced programs that exercise known boundaries of the semantics. They stay
outside `corpus/`, so `difftest corpus` and `quick` do not treat a known
unsupported module effect as an agreement. Run a case explicitly:

```
cargo run -p contract-difftest -- corpus semantics/pending/<name>.contract
```

When both evaluators agree, move the case into `semantics/corpus/` beside
its kind. Keep the comparison unchanged.
