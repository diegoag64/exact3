# exact: command reference

Generated from `cli/tables/operations.toml`; do not edit. `exact help <verb>` prints a verb's entry and `exact ops <verb> --json` its input and output schemas. Refusals are explained in [the diagnostic reference](../diag/REFERENCE.md).

## exact

```text
exact: Exact's one command.

Usage: exact <verb> [host] [target] [--flag]...

Verbs:
  help     Print help for exact or for one verb.
  version  Print exact's version.
  ops      Print the operation table and each operation's schemas.
  explain  Explain a diagnostic id, with a failing and a repaired example.
  fix      Apply the machine-applicable fixes in a file of records.
  governs  Print the LLPs, properties, decisions and checks that govern a path.

Hosts: web, ios, macos, android, linux, windows, watchos, tvos. Each verb's help names the hosts it runs on.

Flags, for every verb:
  --json    Print the result envelope as JSON.
  --strict  Count warnings: one makes the verdict `findings`.
  --help    Print the verb's help; the same as `exact help <verb>`.

Exit codes: 0 pass, 1 findings, 2 usage, 3 environment, 4 internal error.
`exact help <verb>` describes a verb; `exact ops` prints the table with its schemas.
```

The parser's refusals, for every verb: [`cli.missing-verb`](../diag/REFERENCE.md#cli.missing-verb), [`cli.unknown-verb`](../diag/REFERENCE.md#cli.unknown-verb), [`cli.host-unsupported`](../diag/REFERENCE.md#cli.host-unsupported), [`cli.unexpected-argument`](../diag/REFERENCE.md#cli.unexpected-argument), [`cli.missing-argument`](../diag/REFERENCE.md#cli.missing-argument), [`cli.unknown-flag`](../diag/REFERENCE.md#cli.unknown-flag), [`cli.argument-encoding`](../diag/REFERENCE.md#cli.argument-encoding), [`cli.output-failed`](../diag/REFERENCE.md#cli.output-failed), [`cli.internal`](../diag/REFERENCE.md#cli.internal).

## `help`

```text
exact help: Print help for exact or for one verb.

Usage: exact help [verb]

Without a target, lists every verb with its summary, the hosts and the global
flags. With a verb, prints its usage, hosts, target, flags, effects and
refusals. `exact <verb> --help` is the same.

Hosts: none; it takes no host.
Target: <verb>, optional. The verb to describe.
Global flags: --json, --strict, --help.
Side effects: none.
Progress: none. Cancellation: instant.
Refusals: the parser's.
`exact explain <id>` explains a refusal.
```

Its result, when it passes:

```json
{
  "additionalProperties": false,
  "properties": {
    "text": {
      "description": "The help page.",
      "type": "string"
    },
    "verb": {
      "description": "The verb described, or null for the list.",
      "type": [
        "string",
        "null"
      ]
    }
  },
  "required": [
    "verb",
    "text"
  ],
  "type": "object"
}
```

## `version`

```text
exact version: Print exact's version.

Usage: exact version

Prints the version of exact and of the envelope it returns, and how many verbs
and diagnostic ids it holds.

Hosts: none; it takes no host.
Target: none.
Global flags: --json, --strict, --help.
Side effects: none.
Progress: none. Cancellation: instant.
Refusals: the parser's.
`exact explain <id>` explains a refusal.
```

Its result, when it passes:

```json
{
  "additionalProperties": false,
  "properties": {
    "diagnostics": {
      "description": "The number of diagnostic ids.",
      "type": "integer"
    },
    "envelope": {
      "description": "The version of the envelope's shape.",
      "type": "integer"
    },
    "tool": {
      "const": "exact"
    },
    "verbs": {
      "type": "integer"
    },
    "version": {
      "type": "string"
    }
  },
  "required": [
    "tool",
    "version",
    "envelope",
    "verbs",
    "diagnostics"
  ],
  "type": "object"
}
```

## `ops`

```text
exact ops: Print the operation table and each operation's schemas.

Usage: exact ops [verb]

Prints every row of the operation table, or one verb's: its hosts, target,
flags, side effects, progress, cancellation and refusals, with the JSON schema
of its input and of the envelope it returns. With --json, the schemas are data
for a tool to read.

Hosts: none; it takes no host.
Target: <verb>, optional. Print only this verb's row.
Global flags: --json, --strict, --help.
Side effects: none.
Progress: none. Cancellation: instant.
Refusals: the parser's.
`exact explain <id>` explains a refusal.
```

Its result, when it passes:

```json
{
  "$defs": {
    "flag": {
      "additionalProperties": false,
      "properties": {
        "help": {
          "type": "string"
        },
        "name": {
          "type": "string"
        }
      },
      "required": [
        "name",
        "help"
      ],
      "type": "object"
    }
  },
  "additionalProperties": false,
  "properties": {
    "budget": {
      "additionalProperties": false,
      "properties": {
        "help_bytes": {
          "type": "integer"
        },
        "verbs": {
          "type": "integer"
        }
      },
      "required": [
        "verbs",
        "help_bytes"
      ],
      "type": "object"
    },
    "flags": {
      "items": {
        "$ref": "#/$defs/flag"
      },
      "type": "array"
    },
    "hosts": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "operations": {
      "items": {
        "additionalProperties": false,
        "properties": {
          "cancellation": {
            "enum": [
              "instant",
              "per-file"
            ]
          },
          "description": {
            "type": "string"
          },
          "flags": {
            "items": {
              "$ref": "#/$defs/flag"
            },
            "type": "array"
          },
          "hosts": {
            "items": {
              "type": "string"
            },
            "type": "array"
          },
          "input_schema": {
            "type": "object"
          },
          "output_schema": {
            "type": "object"
          },
          "progress": {
            "enum": [
              "none",
              "events"
            ]
          },
          "refusals": {
            "items": {
              "type": "string"
            },
            "type": "array"
          },
          "side_effects": {
            "items": {
              "enum": [
                "writes-files",
                "network",
                "spawns",
                "device"
              ]
            },
            "type": "array"
          },
          "summary": {
            "type": "string"
          },
          "target": {
            "anyOf": [
              {
                "type": "null"
              },
              {
                "additionalProperties": false,
                "properties": {
                  "help": {
                    "type": "string"
                  },
                  "name": {
                    "type": "string"
                  },
                  "required": {
                    "type": "boolean"
                  }
                },
                "required": [
                  "name",
                  "required",
                  "help"
                ],
                "type": "object"
              }
            ]
          },
          "verb": {
            "type": "string"
          }
        },
        "required": [
          "verb",
          "summary",
          "description",
          "hosts",
          "target",
          "flags",
          "side_effects",
          "progress",
          "cancellation",
          "refusals",
          "input_schema",
          "output_schema"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "refusals": {
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "hosts",
    "flags",
    "refusals",
    "budget",
    "operations"
  ],
  "type": "object"
}
```

## `explain`

```text
exact explain: Explain a diagnostic id, with a failing and a repaired example.

Usage: exact explain [id]

Without a target, lists every diagnostic id with its class and title. With an
id, prints its rule, the failing input of its fixture, the record that input
produces and, when the record has a machine-applicable fix, the repaired
input.

Hosts: none; it takes no host.
Target: <id>, optional. A diagnostic id, such as cli.unknown-verb.
Global flags: --json, --strict, --help.
Side effects: none.
Progress: none. Cancellation: instant.
Refusals: explain.unknown-id, and the parser's.
`exact explain <id>` explains a refusal.
```

Its result, when it passes:

```json
{
  "$defs": {
    "files": {
      "items": {
        "additionalProperties": false,
        "properties": {
          "path": {
            "type": "string"
          },
          "text": {
            "type": "string"
          }
        },
        "required": [
          "path",
          "text"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "additionalProperties": false,
  "properties": {
    "entries": {
      "items": {
        "additionalProperties": false,
        "properties": {
          "class": {
            "enum": [
              "finding",
              "usage",
              "environment",
              "internal"
            ]
          },
          "failing": {
            "$ref": "#/$defs/files"
          },
          "id": {
            "type": "string"
          },
          "layer": {
            "type": "string"
          },
          "record": {
            "$ref": "#/$defs/record"
          },
          "repaired": {
            "anyOf": [
              {
                "type": "null"
              },
              {
                "$ref": "#/$defs/files"
              }
            ]
          },
          "rule": {
            "type": "string"
          },
          "severity": {
            "enum": [
              "error",
              "warning"
            ]
          },
          "title": {
            "type": "string"
          }
        },
        "required": [
          "id",
          "layer",
          "class",
          "severity",
          "title"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "entries"
  ],
  "type": "object"
}
```

## `fix`

```text
exact fix: Apply the machine-applicable fixes in a file of records.

Usage: exact fix <records> [--dry-run]

Reads a result envelope (any `exact <verb> --json`) or a JSON array of
diagnostic records, and applies every machine-applicable edit, consequences'
included. Each file is decided on its own: replaced atomically with all its
edits, or left as it was. Every edit is listed with its outcome and reason.
Command fixes are not run; they are next commands, with their applicability.

Hosts: none; it takes no host.
Target: <records>, required. The file of records, or of an envelope, to apply.
Flags:
  --dry-run  Rehearse every step but the rename; change no file.
Global flags: --json, --strict, --help.
Side effects: writes-files.
Progress: none. Cancellation: per-file.
Refusals: fix.records-malformed, fix.io-failed, fix.stale-revision, fix.edit-invalid, fix.not-machine-applicable, fix.unrepaired, and the parser's.
`exact explain <id>` explains a refusal.
```

Its result, when it passes:

```json
{
  "$defs": {
    "fix_outcome": {
      "enum": [
        "applied",
        "would-apply",
        "skipped",
        "failed"
      ]
    },
    "fix_reason": {
      "anyOf": [
        {
          "type": "null"
        },
        {
          "additionalProperties": false,
          "properties": {
            "detail": {
              "type": "string"
            },
            "id": {
              "type": "string"
            }
          },
          "required": [
            "id",
            "detail"
          ],
          "type": "object"
        }
      ],
      "description": "Why it was skipped or failed; null when applied or it would be."
    }
  },
  "additionalProperties": false,
  "description": "`exact fix` lists every edit of every record, consequences included, as one item with one outcome: applied, would-apply, skipped or failed, with a reason that names a diagnostic id. An edit that is not machine-applicable is skipped. Each file is decided on its own, all its edits or none: one that is not a regular file (a directory, FIFO, socket, device, or nothing) is skipped without being opened, as is one with a second hard link (Unix only: on Windows the standard library does not give the count, and there is no check); one whose content is not the revision its edits name is skipped as stale; one whose edits do not fit or overlap is skipped. Otherwise the new content is written into a copy of the file, which keeps its mode (and on macOS its ACLs and extended attributes; the owner only when the process may set it), checked, and renamed over it: interrupted, the file is wholly old or wholly new. An I/O error fails the file and leaves it as it was. A dry run rehearses every step but the rename. The verdict is findings when any item is skipped or failed, or when an error record is left that no applied edit repairs.",
  "properties": {
    "counts": {
      "additionalProperties": false,
      "description": "How many items had each outcome.",
      "properties": {
        "applied": {
          "minimum": 0,
          "type": "integer"
        },
        "failed": {
          "minimum": 0,
          "type": "integer"
        },
        "skipped": {
          "minimum": 0,
          "type": "integer"
        },
        "would_apply": {
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "applied",
        "would_apply",
        "skipped",
        "failed"
      ],
      "type": "object"
    },
    "dry_run": {
      "type": "boolean"
    },
    "files": {
      "description": "The items grouped by file and outcome, in order of first appearance: a file has two rows only when it holds edits that need a reader beside machine-applicable ones.",
      "items": {
        "additionalProperties": false,
        "properties": {
          "items": {
            "description": "How many items it groups.",
            "minimum": 1,
            "type": "integer"
          },
          "outcome": {
            "$ref": "#/$defs/fix_outcome"
          },
          "path": {
            "description": "The first spelling of the file among its items.",
            "type": "string"
          },
          "reason": {
            "$ref": "#/$defs/fix_reason"
          }
        },
        "required": [
          "path",
          "outcome",
          "reason",
          "items"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "items": {
      "description": "One per edit of every record, consequences included: records depth first, in file order.",
      "items": {
        "additionalProperties": false,
        "properties": {
          "file": {
            "description": "The path as the edit writes it.",
            "type": "string"
          },
          "fix": {
            "description": "The fix's title.",
            "type": "string"
          },
          "outcome": {
            "$ref": "#/$defs/fix_outcome"
          },
          "reason": {
            "$ref": "#/$defs/fix_reason"
          },
          "record": {
            "description": "The id of the record whose fix it is.",
            "type": "string"
          }
        },
        "required": [
          "record",
          "fix",
          "file",
          "outcome",
          "reason"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "dry_run",
    "items",
    "files",
    "counts"
  ],
  "type": "object"
}
```

## `governs`

```text
exact governs: Print the LLPs, properties, decisions and checks that govern a path.

Usage: exact governs <path>

The LLPs whose `**Governs:**` line covers the path, nearest first, with their
properties; the LLPs cited under it; the commands that judge it; its owner. A
path nothing governs is a finding.

Hosts: none; it takes no host.
Target: <path>, required. A file or directory, read from the current directory.
Global flags: --json, --strict, --help.
Side effects: none.
Progress: none. Cancellation: instant.
Refusals: governs.ungoverned, governs.unknown-llp, governs.malformed, governs.no-record, and the parser's.
`exact explain <id>` explains a refusal.
```

Its result, when it passes:

```json
{
  "additionalProperties": false,
  "properties": {
    "checks": {
      "items": {
        "additionalProperties": false,
        "properties": {
          "command": {
            "type": "string"
          },
          "gate": {
            "description": "Whether it runs in the 30 s gate; null when nothing records it.",
            "type": [
              "boolean",
              "null"
            ]
          },
          "judges": {
            "description": "Property ids, and copy records as `copied/<file>:<path>`.",
            "items": {
              "type": "string"
            },
            "type": "array"
          }
        },
        "required": [
          "command",
          "gate",
          "judges"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "decisions": {
      "description": "Each LLP cited in the files under the path, in number order. A number with no document is a finding instead.",
      "items": {
        "additionalProperties": false,
        "properties": {
          "number": {
            "type": "string"
          },
          "sections": {
            "items": {
              "type": "string"
            },
            "type": "array"
          },
          "sites": {
            "minimum": 1,
            "type": "integer"
          },
          "status": {
            "enum": [
              "full",
              "stub"
            ]
          },
          "title": {
            "type": "string"
          }
        },
        "required": [
          "number",
          "title",
          "status",
          "sites",
          "sections"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "documents": {
      "description": "The LLPs that govern it, nearest first: scope `path` (a pattern covers it, the most specific first), then `within` (a pattern lies inside it).",
      "items": {
        "additionalProperties": false,
        "properties": {
          "file": {
            "type": "string"
          },
          "number": {
            "type": "string"
          },
          "patterns": {
            "items": {
              "type": "string"
            },
            "type": "array"
          },
          "properties": {
            "items": {
              "additionalProperties": false,
              "properties": {
                "check": {
                  "description": "Null only while unmeasured.",
                  "type": [
                    "string",
                    "null"
                  ]
                },
                "id": {
                  "type": "string"
                },
                "statement": {
                  "type": "string"
                },
                "status": {
                  "enum": [
                    "holds",
                    "fails",
                    "unmeasured"
                  ]
                }
              },
              "required": [
                "id",
                "statement",
                "check",
                "status"
              ],
              "type": "object"
            },
            "type": "array"
          },
          "scope": {
            "enum": [
              "path",
              "within"
            ]
          },
          "stated": {
            "description": "Its `**Status:**` line.",
            "type": "string"
          },
          "status": {
            "enum": [
              "full",
              "stub"
            ]
          },
          "superseded_by": {
            "items": {
              "type": "string"
            },
            "type": "array"
          },
          "supersedes": {
            "items": {
              "type": "string"
            },
            "type": "array"
          },
          "title": {
            "type": "string"
          }
        },
        "required": [
          "number",
          "title",
          "file",
          "status",
          "stated",
          "scope",
          "patterns",
          "supersedes",
          "superseded_by",
          "properties"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "files_from": {
      "description": "`git`: the files git tracks and the untracked files it does not ignore; `walk`: a walk, where git does not answer for the root.",
      "enum": [
        "git",
        "walk"
      ]
    },
    "files_read": {
      "description": "The files under the path read for citations.",
      "minimum": 0,
      "type": "integer"
    },
    "kind": {
      "enum": [
        "file",
        "directory",
        "absent"
      ]
    },
    "owner": {
      "description": "`map` is `absent` with no owners.toml, `malformed` when it cannot be read or does not parse, else `owners.toml` with the most specific entry covering the path (null for none).",
      "properties": {
        "entry": {
          "type": [
            "object",
            "null"
          ]
        },
        "map": {
          "enum": [
            "absent",
            "malformed",
            "owners.toml"
          ]
        }
      },
      "required": [
        "map"
      ],
      "type": "object"
    },
    "path": {
      "description": "From the repository's root, with no trailing slash; empty for the root.",
      "type": "string"
    }
  },
  "required": [
    "path",
    "kind",
    "files_read",
    "files_from",
    "documents",
    "decisions",
    "checks",
    "owner"
  ],
  "type": "object"
}
```
