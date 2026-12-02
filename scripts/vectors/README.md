# Vector tools

Development-only scripts that cross-check Tensorseed test vectors with
independent implementations. Nothing here is shipped, and nothing here
reads a key or sends a transaction.

```sh
pnpm --dir scripts/vectors install --frozen-lockfile
pnpm --dir scripts/vectors check
```

| Script | Checks |
|---|---|
| `eas-schema-uid.mjs` | The EAS schema UID in `crates/tensorseed-verify/tests/fixtures/vectors/eas-schema.json`, computed with the EAS SDK and with viem |

The Rust side of every vector lives in
`crates/tensorseed-verify/tests/vectors.rs`; see the README next to the
vector files for what each file is and how it is regenerated.
