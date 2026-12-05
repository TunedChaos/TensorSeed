# Sell inference from a verified mirror

You already pull or seed models with Tensorseed. This guide turns a
verified local copy into an OpenAI compatible endpoint you can list on an
inference marketplace, or keep for your own apps. The steps are:

1. pull a model and check its license;
2. verify the copy against the signed catalog;
3. install an inference engine (llama.cpp or vLLM, not bundled);
4. start it with `tensorseed serve-inference`;
5. put an authenticating TLS reverse proxy in front of it;
6. list the endpoint on a marketplace.

Tensorseed does not bundle an inference engine and has no marketplace
code. You install the engine separately (llama.cpp for GGUF files, vLLM
for safetensors; see [section 3](#3-install-an-inference-engine)).
Tensorseed verifies the weights, starts that engine, waits until it
answers, and prints the values a marketplace asks for. Any OpenAI
compatible marketplace or your own gateway works the same way; the
example below uses the fields most marketplaces ask for.

> **Not legal advice.** The commercial serving marks in this guide come from
> the license id only. A license can carry terms the id does not show, and
> your situation can differ. Read the model's license, and ask a lawyer when
> money is involved.

## 1. Pick a model you may serve commercially

Every catalog entry shows a commercial serving mark derived from its
license id:

| Mark | Meaning | Examples |
|---|---|---|
| `allowed` | Permissive license without field of use limits. Keep the license and notices. | `apache-2.0`, `mit`, `bsd-3-clause`, `cc-by-4.0` |
| `restricted` | Commercial use is allowed with conditions you must follow. | `llama3.x` (separate license from Meta above 700M monthly active users, Acceptable Use Policy, "Built with Llama"), `gemma` (Prohibited Use Policy), OpenRAIL family (use based restrictions), `agpl-3.0` |
| `forbidden` | Non-commercial or research only. | `cc-by-nc-4.0`, `cc-by-nc-sa-4.0`, `mrl`, `apple-amlr` |
| `unknown` | Missing, `other`, or custom. Read the license yourself. | `other` |

```sh
tensorseed list --commercial              # allowed or restricted only
tensorseed list --commercial-serving allowed
tensorseed list --json                    # ts.list/1 with commercial_serving and commercial_note
tensorseed show org/name                  # the manifest; the mark is printed on stderr
```

The mark is computed on your machine from fields the catalog already signs
(the license id and class). It is not part of the signed catalog, so older
clients and existing signatures are unaffected. The table lives in one
place, `crates/tensorseed-core/src/commercial.rs`, and the explorer and
Tensorseed Desktop use the same table.

## 2. Pull and verify

Pull only the file you will serve. For a GGUF repo with several
quantizations, pick one:

```sh
tensorseed pull Qwen/Qwen2.5-1.5B-Instruct-GGUF \
  --include 'qwen2.5-1.5b-instruct-q4_k_m.gguf' --include LICENSE --include README.md
tensorseed verify ~/.local/share/tensorseed/downloads/Qwen/Qwen2.5-1.5B-Instruct-GGUF
```

For vLLM, pull the whole safetensors checkpoint (`config.json`, the
tokenizer files, and every `.safetensors` shard).

## 3. Install an inference engine

Tensorseed does not bundle an inference engine. You install one yourself,
next to Tensorseed, and `serve-inference` starts it. The engines are
large, need builds that match your GPU (CUDA, ROCm, Metal, Vulkan, or
CPU), and release often, so you get them from their own projects and
update them on your own schedule. Tensorseed works the same without
one: pull, verify, and seed never need an engine.

| Engine | Serves | Binary Tensorseed runs |
|---|---|---|
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | GGUF files | `llama-server` |
| [vLLM](https://docs.vllm.ai/) | safetensors checkpoints | `vllm` |

**llama.cpp** (`llama-server`):

- Windows: `winget install llama.cpp`, or a zip from the
  [llama.cpp releases page](https://github.com/ggml-org/llama.cpp/releases)
  (pick the build for your GPU, for example CUDA or Vulkan).
- macOS: `brew install llama.cpp`.
- Linux: `brew install llama.cpp`, your distribution's package where
  there is one (for example `sudo dnf install llama-cpp` on Fedora or
  `sudo pacman -S llama-cpp` on Arch), or an archive from the
  [releases page](https://github.com/ggml-org/llama.cpp/releases).
- Any OS: a source build, as described in the project's
  [install guide](https://github.com/ggml-org/llama.cpp/blob/master/docs/install.md).

**vLLM** (`vllm`) needs Linux and a supported GPU (a recent NVIDIA GPU,
or an AMD GPU with ROCm). On Windows, run it inside WSL 2 together with a
Linux build of Tensorseed. Install it with pip in its own virtual
environment:

```sh
python3 -m venv ~/vllm-env
~/vllm-env/bin/pip install vllm
~/vllm-env/bin/vllm --version
```

See the [vLLM installation guide](https://docs.vllm.ai/en/latest/getting_started/installation/)
for the GPU and Python versions each release supports.

**Tested versions (0.4.0).** Signed responses and usage receipts are
tested by hand against llama.cpp build 12366 (commit `31953bcf7`) and
vLLM v0.34.0. Newer releases usually work; if a receipt shows `-` for
usage where you expect numbers, compare with these versions first.

### How Tensorseed finds the engine

In this order:

1. `inference.llama_server` or `inference.vllm` in the config, when set:
   a full path, or a bare name looked up on `PATH`.
2. `TENSORSEED_INFERENCE__LLAMA_SERVER` or `TENSORSEED_INFERENCE__VLLM`,
   which set those same keys for one run (environment variables override
   the config file).
3. Otherwise `llama-server` or `vllm` on `PATH`.

```toml
[inference]
llama_server = ""                # "" = llama-server on PATH; or a full path
vllm = "~/vllm-env/bin/vllm"     # a vLLM in a virtual environment
host = "127.0.0.1"               # keep loopback; the reverse proxy is public
port = 8090
llama_server_args = []           # e.g. ["-c", "8192", "-ngl", "99"]
vllm_args = []                   # e.g. ["--max-model-len", "8192"]
api_key_env = ""                 # env var holding an upstream API key, e.g. "TS_UPSTREAM_KEY"
ready_timeout_secs = 600         # wait this long for /v1/models
```

For one run, without editing the config:

```sh
TENSORSEED_INFERENCE__LLAMA_SERVER=/opt/llama.cpp/bin/llama-server \
  tensorseed serve-inference Qwen/Qwen2.5-1.5B-Instruct-GGUF
```

```powershell
$env:TENSORSEED_INFERENCE__LLAMA_SERVER = "C:\llama.cpp\llama-server.exe"
tensorseed serve-inference Qwen/Qwen2.5-1.5B-Instruct-GGUF
```

### When the engine is missing

`serve-inference` verifies the copy and checks the license first, then
stops before starting anything:

```text
error: llama.cpp is not installed: `llama-server` was not found on PATH. Tensorseed does not bundle inference engines; install llama.cpp, which provides llama-server, with `winget install llama.cpp` (Windows), `brew install llama.cpp` (macOS, Linux), your distribution's llama-cpp package, or a release archive from https://github.com/ggml-org/llama.cpp/releases. Then put llama-server on PATH, set inference.llama_server in the config to its full path, or set TENSORSEED_INFERENCE__LLAMA_SERVER for one run. See https://github.com/TunedChaos/TensorSeed/blob/main/docs/SELL-INFERENCE.md#3-install-an-inference-engine (--print-command prints the engine command without starting it)
```

A configured path that is not an executable file says so instead of "on
PATH". `--print-command` still works without an engine and prints the
command it would run, with a note that the engine was not found.
`reference-logprobs` and `claim-serving` give the same message (they can
also use an engine that is already running, through `--endpoint` and
`--engine-version`).

`tensorseed doctor` checks this section when it is present: whether each
binary is found, whether the port is free, and whether the API key
variable is set (it never prints the value).

## 4. Serve it

```sh
tensorseed serve-inference ~/.local/share/tensorseed/downloads/Qwen/Qwen2.5-1.5B-Instruct-GGUF \
  --model-id qwen2.5-1.5b-instruct --public-url https://llm.example.com/v1
```

You can also pass a repo id (`tensorseed serve-inference Qwen/Qwen2.5-1.5B-Instruct-GGUF`)
to serve the default pull directory. What happens:

1. **Verification first.** Every file is hashed against the signed
   manifest (the stored `.tensorseed/manifest.json`, or the catalog). A
   missing or changed file, an unsigned manifest, or a takedown stops here,
   and nothing is served.
2. **License check.** `forbidden` licenses are refused unless you pass
   `--i-have-rights` (for example, you hold a separate license or will not
   charge). `restricted` and `unknown` print a warning with the main
   conditions.
3. **Runtime choice.** GGUF goes to llama.cpp and safetensors to vLLM
   (`--runtime` overrides). With several GGUF files, pick one with
   `--file`. vLLM reads the whole directory, so Tensorseed refuses to start
   it while files that are not in the manifest sit next to the weights.
4. **Start and wait.** The runtime starts with the model id as its alias
   (`--alias` for llama.cpp, `--served-model-name` for vLLM) and Tensorseed
   waits until `/v1/models` lists it.
5. **Record.** Tensorseed writes `.tensorseed/served-weights.json` and
   prints:

```text
serving Qwen/Qwen2.5-1.5B-Instruct-GGUF with llama.cpp
  base_url  http://127.0.0.1:8090/v1
  model id  qwen2.5-1.5b-instruct
  public    https://llm.example.com/v1
  record    .../.tensorseed/served-weights.json (unsigned, ts.served-weights/0)
```

Ctrl-C stops the runtime. To run it yourself or under a service manager,
`--print-command` prints the exact command after verification and the
license check, and exits:

```sh
tensorseed serve-inference Qwen/Qwen2.5-1.5B-Instruct-GGUF --print-command
# llama-server --model /home/me/.local/share/tensorseed/downloads/Qwen/Qwen2.5-1.5B-Instruct-GGUF/qwen2.5-1.5b-instruct-q4_k_m.gguf --alias Qwen/Qwen2.5-1.5B-Instruct-GGUF --host 127.0.0.1 --port 8090
```

Arguments after `--` go to the runtime:
`tensorseed serve-inference <dir> -- -ngl 99 -c 8192`.

### The served weights record

`.tensorseed/served-weights.json` records the catalog, the manifest key
and the SHA-256 of the signed manifest value, the revision, the license
and its mark, the runtime and the file it loads, the served model id,
the local and public base URLs, and every verified file with its SHA-256.

Without `--sign`, that file is an unsigned `ts.served-weights/0` record
for local bookkeeping. It is not evidence and should not be published as
a claim.

With `--sign` (see [Sign responses](#sign-responses)), or with
`claim-serving`, the same path holds a `ts.served-weights/1` claim: the
same facts plus the engine version, the response signing public key, an
optional seller wallet, expiry (since 0.3.1), and `claim_sha256`, which
your wallet can sign. The signed format shipped in 0.3.0. It is a
statement you make and can be held to, not proof of what runs.

## 5. Expose it safely

Never put the runtime itself on the internet. Keep `host = "127.0.0.1"` and
put a reverse proxy in front that terminates TLS and checks an API key.

1. Pick a long random upstream key and keep it out of shell history and
   config files, for example in a root only environment file loaded by your
   service manager.
2. Optionally have the runtime require the same key: set
   `api_key_env = "TS_UPSTREAM_KEY"`. Tensorseed passes the value to
   llama.cpp as `LLAMA_API_KEY` or to vLLM as `VLLM_API_KEY`, never on the
   command line, so it does not show in `ps`. This protects the runtime
   from other local users too.
3. Have the proxy require the key on every request. Some marketplaces
   health check `GET /v1/models` without the key; if yours does, allow only
   that one path without it (it lists model ids, nothing else).

A Caddy example (automatic TLS). Caddy substitutes `{$TS_UPSTREAM_KEY}`
from its own environment when it loads the file, so start it with that
variable set:

```caddyfile
llm.example.com {
	@models {
		method GET
		path /v1/models
	}
	@authorized header Authorization "Bearer {$TS_UPSTREAM_KEY}"

	handle @models {
		reverse_proxy 127.0.0.1:8090 {
			header_up Authorization "Bearer {$TS_UPSTREAM_KEY}"
		}
	}
	handle @authorized {
		reverse_proxy 127.0.0.1:8090
	}
	handle {
		respond "unauthorized" 401
	}
	request_body {
		max_size 1MB
	}
}
```

With nginx, the same shape: a `location = /v1/models` block, and a
`location /v1/` block that returns 401 unless `$http_authorization`
matches, both with `proxy_pass http://127.0.0.1:8090;`,
`proxy_buffering off;` (for streamed responses), and a TLS certificate.

Also consider a request rate limit at the proxy, a firewall that only
opens 443, and watching the runtime's logs for abuse. Check the result
from outside:

```sh
curl -s https://llm.example.com/v1/models
curl -s -o /dev/null -w '%{http_code}\n' https://llm.example.com/v1/chat/completions   # expect 401
curl -s https://llm.example.com/v1/chat/completions \
  -H "Authorization: Bearer $TS_UPSTREAM_KEY" -H 'content-type: application/json' \
  -d '{"model":"qwen2.5-1.5b-instruct","messages":[{"role":"user","content":"hello"}],"max_tokens":16}'
```

## 6. List it on a marketplace

Most OpenAI compatible marketplaces ask for the same three things: a model
id, a base URL, and a price, usually on a seller or provider page. Field
names vary; a typical form looks like this:

| Field | Value |
|---|---|
| Model | the `model id` that `serve-inference` printed, e.g. `qwen2.5-1.5b-instruct` |
| base_url | your public URL, e.g. `https://llm.example.com/v1` |
| Price | your price, often per million input tokens; some marketplaces set the output price from it |
| Upstream key (optional, where offered) | the `TS_UPSTREAM_KEY` value; the marketplace stores it and sends it as a bearer token when it proxies calls |

Many marketplaces health check offers against the seller's `/models`
endpoint (`<base_url>/models`), so that URL must answer from the internet
with a list that contains your model id. If the offer never turns healthy, check
`curl https://llm.example.com/v1/models` from another network first.

Use a model id buyers will search for. If another seller already offers the
same weights, matching their id puts you in the same order book. With
signed responses (below), a buyer can tell which offers claim the exact
catalog revision you verified, and tie every answer to that claim.

Marketplaces and gateways: the checks you can run on a listing (claim
discovery and hashing, catalog matching, response signatures, logprob
challenges, and suggested trust tiers) are in
[INTEGRATE-A-MARKETPLACE.md](INTEGRATE-A-MARKETPLACE.md).

### Publish reference logprobs and check yourself

A marketplace that wants to see that your endpoint really runs the
weights you listed can send rare logprob challenges: ordinary requests
whose next-token logprobs were computed ahead of time from a verified copy
of the same file (design: [plans/verified-serving.md](plans/verified-serving.md),
section 5.2). Three commands cover this today: `reference-logprobs`,
`calibrate-reference`, and `check-endpoint`. None holds a wallet or
marketplace key.

Generate a reference set from your verified copy. It re-hashes the copy
like `serve-inference`, starts the runtime on a private loopback port,
asks each challenge with fixed decoding (`temperature` 0, a fixed seed,
`logprobs`, `top_logprobs` 5), and stops the runtime. By default it makes
5 whole passes over the set (`--samples`) and records the per-token
median, so one unusual answer cannot become the expected value:

```sh
tensorseed reference-logprobs Qwen/Qwen2.5-1.5B-Instruct-GGUF \
  --file qwen2.5-1.5b-instruct-q4_k_m.gguf \
  --count 32 --out ref-q4_k_m.json --commitment ref-q4_k_m.commit.json
```

- `ref-q4_k_m.json` (`ts.reference-logprobs/1`) holds the prompts and the
  expected values. It is written readable only by you. Treat it as
  secret until the set is retired: a seller who knows the prompts can
  special-case them. Whoever runs the checks (usually the marketplace)
  should generate and hold its own set.
- `ref-q4_k_m.commit.json` (`ts.reference-logprobs-commitment/1`) is the
  public part: `set_hash`, the manifest hash, revision, file, engine, and
  decoding, with no prompts. Publishing it commits to the set; after the
  set is revealed, anyone can check the file against `set_hash` and
  regenerate the expectations with the same command.
- Each quantization is its own set. A q2_k reference is not valid for a
  q4_k_m listing.
- Prompts are generated from a random seed by a published method
  (`ts.challenge-gen/1`), or read from `--prompts file.json` (chat
  `messages` or completions `prompt`). `--gen-seed` makes the set
  reproducible.
- `--endpoint http://127.0.0.1:8090/v1` uses a server that is already
  running instead of starting one. It must be serving the same file.
- `--samples 1` writes a single-sample set in the 0.3.0 shape. Files
  with more than one sample, or calibrated (below), are rejected by
  0.3.0 binaries, which refuse unknown fields; 0.3.0 files still work.

Calibrate the set against a server you run yourself for the same file
before you publish anything. It sends the whole set `--runs` times
(default 10), measures how far honest answers drift on your engine, and
writes the tolerances into a copy of the set:

```sh
tensorseed calibrate-reference http://127.0.0.1:8090/v1 -r ref-q4_k_m.json \
  -o ref-q4_k_m.cal.json --commitment ref-q4_k_m.cal.commit.json
```

The calibration is part of the sealed set, so the calibrated file gets a
new `set_hash`. Publish the calibrated commitment, not the first one.
How the tolerances are derived, and measured numbers per quantization,
are in [plans/verified-serving.md](plans/verified-serving.md) section
5.7.1.

Then check an endpoint against the set:

```sh
TS_CHECK_KEY=... tensorseed check-endpoint https://llm.example.com/v1 \
  --reference ref-q4_k_m.cal.json --sample 8 --api-key-env TS_CHECK_KEY
```

It sends a sample of the challenges (`--sample`, `--concurrency`,
`--timeout`), compares the returned `top_logprobs` with the expected ones,
and prints a verdict per challenge: `pass`, `fail`, `inconclusive`
(errors, timeouts, or attempts that disagree), or `unsupported` (the
endpoint returns no logprobs). The overall verdict is decided over the
whole sample, because honest answers drift a little and one challenge
can land just outside tolerance:

- any unsigned or badly signed answer under a claim fails the run;
- more than 25% of the answered challenges outside tolerance fails it
  (`--max-fail-fraction`);
- a median deviation above 0.35 nats fails it (`--max-median`);
- fewer than half the challenges answered is `inconclusive`, and no
  logprobs at all is `unsupported`;
- otherwise it passes. `--max-fail-fraction 0` restores the 0.3.0 rule,
  where any failing challenge fails the run.

Exit status is 0 for
pass, 1 for fail, and 2 for inconclusive, unsupported, or an error that
prevents a verdict. `--json` prints a `ts.check-endpoint/1` report with no
prompt text and no credentials. The API key is read from the variable you
name, never from the command line.

Per challenge, the defaults are a mean absolute deviation of at most 0.5
nats and no single token off by more than 2 nats (`--max-mean-abs`,
`--max-token-abs`), and a challenge fails only when all 3 attempts
(`--repeats`) fail. A calibrated set brings its own tolerances, which
`check-endpoint` uses unless you pass flags; the report says which were
used (`tolerance_source`) and why the run passed or failed (`decision`).
Even the same file on the same llama.cpp build is not bit-identical
across requests, because the prompt cache and batching change the
arithmetic. What a marketplace sees, and what a fail means, is in
[INTEGRATE-A-MARKETPLACE.md](INTEGRATE-A-MARKETPLACE.md#64-tolerances-and-what-a-fail-means).
For a self-check against your own llama.cpp server, `--no-prompt-cache` sends llama.cpp's
`cache_prompt: false`; a marketplace should leave it off so challenges
look like normal traffic.

### Sign responses

Signed responses tie every answer to a claim about the exact weights you
serve (design: [plans/verified-serving.md](plans/verified-serving.md),
sections 3, 5.1, and 5.8). They do not prove which model produced an
answer; logprob challenges do that. They make the claim attributable to
you. Tensorseed never holds your wallet key or any marketplace key.

1. Create a response key once. It is written owner-only next to your
   config file; the secret is never printed, and only the public key is
   shown:

   ```sh
   tensorseed response-key create
   tensorseed response-key show
   ```

2. Serve with the signing proxy in front of the runtime. The runtime moves
   to a private loopback port, the proxy takes `127.0.0.1:8090` (so the
   reverse proxy setup above does not change), and a signed-format claim
   `ts.served-weights/1` is written to `.tensorseed/served-weights.json`
   with the response public key, the manifest hash, repo, revision, file,
   engine and version, and endpoint:

   ```sh
   tensorseed serve-inference Qwen/Qwen2.5-1.5B-Instruct-GGUF \
     --file qwen2.5-1.5b-instruct-q4_k_m.gguf --model-id qwen2.5-1.5b-instruct \
     --public-url https://llm.example.com/v1 \
     --sign --wallet 0xYourSellerWallet
   ```

   The signing proxy is part of Tensorseed, but the engine behind it is
   not: `--sign` still needs llama.cpp or vLLM installed as in
   [section 3](#3-install-an-inference-engine). If you run your own engine
   (installed and started by you, on this machine or another), write the
   claim and run the proxy yourself:

   ```sh
   tensorseed claim-serving Qwen/Qwen2.5-1.5B-Instruct-GGUF \
     --file qwen2.5-1.5b-instruct-q4_k_m.gguf --model-id qwen2.5-1.5b-instruct \
     --public-url https://llm.example.com/v1 --wallet 0xYourSellerWallet
   tensorseed sign-responses --upstream http://127.0.0.1:8081 \
     --claim ~/.local/share/tensorseed/downloads/Qwen/Qwen2.5-1.5B-Instruct-GGUF/.tensorseed/served-weights.json
   ```

   `--upstream` is the engine root, without `/v1`. The proxy listens on
   `127.0.0.1:8090` unless you pass `--listen`. `claim-serving` reads the
   engine version from the installed binary; pass `--engine-version` when
   the engine is not installed where Tensorseed can find it.

3. Bind the claim to your wallet (optional, but marketplaces will want
   it). Both commands print the exact message, for example:

   ```
   tensorseed served-weights/1:
   0ede3bbbbaf3d449e0ebc66470d2646ccf6033805120dcc077cf555a3d2bef70
   ```

   How you sign depends on the wallet you named with `--wallet`:

   | `--wallet` | How to sign |
   |---|---|
   | `0x...` (an EVM wallet) | EIP-191 (`personal_sign`) in your own wallet |
   | `solana:<base58 public key>` (0.4.0; an ed25519 wallet family) | Your wallet's "sign message" call over the exact UTF-8 bytes, raw. Never sign a transaction. Tensorseed also prints the message bytes in hex for tools that sign bytes |

   Then attach the signature. Tensorseed checks that it verifies for the
   wallet in the claim:

   ```sh
   tensorseed claim-serving <path to served-weights.json> --sig 0x...
   # a solana: wallet: the 64 byte signature as hex, padded base64, or base58
   tensorseed claim-serving <path to served-weights.json> --sig <signature>
   ```

   Buyers and marketplaces on Tensorseed 0.3.x reject a claim with a
   `solana:` wallet; use a `0x` wallet if they may not have upgraded to
   0.4.0. `revoke-claim --print-message` and `--wallet-sig` follow the same
   rules for each kind.

   Restarting `serve-inference --sign` with the same settings keeps the
   signed claim. Changing the file, model id, endpoint, engine version,
   wallet, or key writes a new claim that needs a new signature.

   To give the claim a lifetime, add `--expires-in 30d` (1 hour to 400
   days) to `serve-inference --sign` or `claim-serving`. Buyers reject an
   expired claim and any response signed after it, so renew before then:
   a restart with the same settings keeps the claim while more than half
   its lifetime remains, and otherwise writes a fresh one to sign. Leave
   it out if buyers may still run Tensorseed 0.3.0, which cannot read a
   claim with `expires_at`.

4. Before you list, check the claim the way a buyer will. From
   anywhere, once the reverse proxy forwards the well-known path (see
   below):

   ```sh
   tensorseed check-claim https://llm.example.com/v1
   ```

   It fetches the claim from your public URL and checks its hash, the
   wallet signature, that `public_base_url` is the URL it was fetched
   from, that the catalog, manifest, and files match a catalog you
   trust, and the license mark recomputed from the catalog. Exit status
   is 0 when every check passes. Details:
   [INTEGRATE-A-MARKETPLACE.md](INTEGRATE-A-MARKETPLACE.md#45-match-the-claim-to-a-catalog-you-trust).

   Since 0.4.2 you can also add `--check-models`. It reads your
   `/v1/models` and checks that it lists the `--model-id` you put in the
   claim, exactly (a marketplace may do the same). Some runtimes list a
   file path or an alias rather than the id you serve; if it reports a
   mismatch, change the claim to the id your runtime lists, or set the
   runtime's served name. The result is a separate line and never changes
   whether the claim itself passes.

5. When you stop serving, or replace the claim, revoke the old one so
   buyers stop trusting it:

   ```sh
   tensorseed revoke-claim <path to served-weights.json> --reason superseded
   ```

   This signs a revocation with your response key and adds it to
   `revocations.json` next to the claim. Reasons are `superseded`,
   `stopped`, `key_compromised` (your response key leaked: every response
   under that claim stops verifying, so create a new key with
   `response-key create --force` and write a new claim), and `other`.
   Responses signed before the revocation time (`--at`, default now)
   stay valid unless the reason is `key_compromised`. To add your
   wallet's signature, run it with `--print-message`, sign the printed
   message in your wallet, and run it again with the same `--at` and
   `--wallet-sig 0x...`. If the response key is lost, the wallet alone
   can revoke: `--no-response-key --wallet-sig 0x...`. A revocation
   cannot be undone.

What the proxy does:

- Forwards every request with its headers unchanged (your
  `Authorization` check still happens at the reverse proxy and, with
  `api_key_env`, at the runtime).
- Uses the buyer's `X-Tensorseed-Request-Id` (1 to 128 of
  `A-Z a-z 0-9 . _ ~ : -`), or mints one, and echoes it.
- Adds `X-Tensorseed-Claim-SHA256`, `-Served-Model`, `-Timestamp`,
  `-Body-SHA256`, and `-Signature` to every JSON response.
- Streams (`"stream": true`) pass through as they arrive and end with
  one extra SSE comment line, `: ts.response-sig/1 timestamp=...
  body_sha256=... signature=...`, which SSE clients ignore. The headers
  say `X-Tensorseed-Signature-Mode: sse-trailer`.
- **0.4.0:** adds a signed usage receipt (`ts.response-sig/2`) next to
  that signature: the `X-Tensorseed-Receipt` header on JSON responses,
  or one more SSE comment line before the v1 line on streams. It binds
  the hash of the buyer's exact request body, the method, path, and
  status, and the token usage your engine reported. Buyers on 0.3.x
  ignore it and keep verifying the v1 signature.
- Serves the claim at
  `https://llm.example.com/.well-known/tensorseed/served-weights.json`
  once your reverse proxy forwards that path too (the Caddy example
  above needs a `handle /.well-known/tensorseed/*` block without the key
  check; the claim holds no secrets).
- Serves your revocations at
  `/.well-known/tensorseed/revocations.json` (read from disk on each
  request; 404 until you revoke something), next to the claim.
- Refuses to start with a claim that has expired or that your own list
  revokes.

**Receipt options (0.4.0).** `serve-inference --sign` and
`sign-responses` take:

- `--receipts both` (the default): the v1 signature and the receipt.
  `--receipts v1` writes no receipts (deprecated; buyers who require
  receipts reject you). `--receipts v2` writes only receipts, for when
  every buyer verifies with 0.4.0 or later; a response that cannot have
  a receipt (a method other than `GET` or `POST`, or a path with
  characters outside `A-Z a-z 0-9 / _ . ~ -`) still gets a v1 signature.
- `--stream-usage off` (the default) or `inject`. Engines report usage
  on a streamed chat completion only when the request asks with
  `"stream_options": {"include_usage": true}`; otherwise the receipt
  says `-` (not reported). `inject` adds that option to streaming
  completion requests that lack it, so receipts carry token counts, but
  it changes the request your engine sees and buyers get one extra
  chunk with empty `choices`. The receipt still names the buyer's
  original request bytes. With vLLM, starting it with
  `--enable-force-include-usage` does the same without touching
  requests.

Set the defaults in the config under `[inference]` as `receipts` and
`stream_usage`. The startup banner prints what the proxy signs.

Do not let the reverse proxy compress or rewrite these responses (no
Caddy `encode`, no nginx `gzip` for JSON or event streams on these
paths): the signature covers the exact bytes the engine returned.

Check a signed response, or your whole endpoint, from anywhere:

```sh
curl -s -D h.txt -o b.json https://llm.example.com/v1/chat/completions \
  -H "Authorization: Bearer $TS_UPSTREAM_KEY" -H 'content-type: application/json' \
  -H 'X-Tensorseed-Request-Id: test-1' \
  -d '{"model":"qwen2.5-1.5b-instruct","messages":[{"role":"user","content":"hello"}],"max_tokens":16}'
tensorseed verify-response --claim https://llm.example.com/v1 \
  --headers h.txt --body b.json --request-id test-1
TS_CHECK_KEY=... tensorseed check-endpoint https://llm.example.com/v1 \
  --reference ref-q4_k_m.json --api-key-env TS_CHECK_KEY --require-signatures
```

`verify-response` exits 0 when the signature, body hash, model, request
id, claim hash, and timestamp (within `--max-skew`, 300 s by default) all check
out, 1 when anything fails, and 2 on an error. It also checks and prints
the usage receipt (0.4.0); add `--request <file with the body you sent>`
to check that it names your request, and `--require-receipt` on either
command to fail without one. For a stream, save it with
`curl -N` and pass the raw file as `--body`. Run it against your public
URL: since 0.3.1 a claim fetched from an address other than its
`public_base_url` (for example the loopback proxy) fails with
`url_mismatch`, so to test locally pass the claim file instead.
`check-endpoint` finds the
claim at the well-known path (or takes `--claim`), sends a fresh request
id with every challenge, and fails any challenge whose answer is
unsigned or badly signed, which fails the whole run; the report lists
the signature status of each challenge and a summary. It also reads
your `revocations.json` from the well-known path: a claim you revoked
fails the run, so check with your current claim. If the reverse proxy
does not forward that path, a 404 is fine, but an error page makes the
run inconclusive.

Buyers and marketplaces can run the same claim and response checks from
Node or a browser with
[`@tensorseed/verify`](https://www.npmjs.com/package/@tensorseed/verify)
on npm:

```sh
pnpm add @tensorseed/verify
# or: npm install @tensorseed/verify
```

See [INTEGRATE-A-MARKETPLACE.md](INTEGRATE-A-MARKETPLACE.md#56-verify-in-javascript)
for a usage example.

### Publish an attestation (optional, 0.4.1 to 0.4.3)

A signed claim is enough to list. If you also want a public, timestamped
statement from your wallet that the claim exists, which you can withdraw
later, Tensorseed can build the data for it. This is optional, a buyer or
marketplace can check your claim without it, and it does not prove which
weights you run; it is your own statement, like the claim.

You need a claim that names a `seller_wallet` and a `--public-url`, and
that the wallet has signed (the same `claim-serving --sig` step as in
[Sign responses](#sign-responses) above).
An unsigned claim is refused, with that command printed. For the `eas`
targets the wallet must be a bare `0x` form; a `solana:` wallet uses the
`sas` targets (since 0.4.3, below). Tensorseed holds no key and sends
nothing: it prints the data, and you send it from your own wallet.

```sh
tensorseed attest-serving --list-targets
tensorseed attest-serving served-weights.json \
  --target eas:base-sepolia --out plan.json
```

Read the decoded fields in the output, then send the transaction to the
printed address from the wallet named in `send from`, with value 0 and the
printed call data. Try the test network target first. Keep the attestation
UID the explorer shows. To check what you published, save the attestation as
JSON and run:

```sh
tensorseed check-attestation served-weights.json \
  --target eas:base-sepolia --attestation attestation.json
```

Since 0.4.2 you can skip the saved copy and read the attestation from a
node you choose, with the UID (or the transaction hash) from the explorer:
`--rpc <url> --uid <uid>`. Pass `--rpc` twice with independent nodes if a
marketplace will rely on the answer. A node URL that holds a provider key
is never printed. The target `eas:robinhood-3p` is a third-party
deployment of the official contracts on Robinhood Chain, not run by
Tensorseed; its plans say so, and the code at its address is pinned.

When you stop serving or replace the claim, revoke both: `revoke-claim`
withdraws the claim, and `tensorseed attest-serving served-weights.json
--target eas:base-sepolia --revoke <uid>` prints the revocation to send from
the same wallet. A revoked attestation cannot be restored; make a new claim
and a new attestation to serve again. The full description, the copy format,
and what marketplaces check are in
[INTEGRATE-A-MARKETPLACE.md](INTEGRATE-A-MARKETPLACE.md#49-on-chain-attestations-041-optional).

**With a Solana wallet (0.4.3).** The `sas:devnet` and `sas:mainnet`
targets publish to the Solana Attestation Service. Rehearse on devnet with
a devnet wallet first. Once per wallet, create your credential and schema
(about 0.0033 SOL of rent, which stays locked):

```sh
tensorseed attest-serving --register-schema -t sas:devnet --authority <your solana wallet>
```

Then, per claim (about 0.0026 SOL of rent, returned when you revoke):

```sh
tensorseed attest-serving served-weights.json -t sas:devnet --out plan.json
```

Each plan lists one transaction's instructions: the program, every account
with its role, and the data in base64. Your wallet is the fee payer and the
only signer. Build and send the transaction from your own wallet or a tool
you trust; check the cluster's genesis hash and the program id in the plan
first. If your signing tool wants a finished transaction, fetch a recent
blockhash and add `--blockhash <hash>` to any of these commands: the plan
then also holds an unsigned transaction to sign (base64 and base58). A
blockhash is good for only about a minute, so sign and send promptly.
Tensorseed never signs or sends. There is no UID to keep: the attestation's address is derived from
the claim, so anyone can check it with only the claim:

```sh
tensorseed check-attestation served-weights.json -t sas:devnet \
  --rpc https://node-a.example --rpc https://node-b.example
```

To revoke, `tensorseed attest-serving served-weights.json -t sas:devnet
--revoke` prints the instruction that closes the attestation account (the
rent comes back). SAS keeps no record of a closed attestation, so also
publish a claim revocation with `revoke-claim`. The SAS program is
upgradeable by its operator; Tensorseed pins its code by hash and
`check-attestation --rpc` fails if it changes, and `--strict-authority`
also fails when the program's upgrade authority changes. Read "Trusting the SAS
program" in
[INTEGRATE-A-MARKETPLACE.md](INTEGRATE-A-MARKETPLACE.md#49-on-chain-attestations-041-optional)
before you rely on it.

## 7. License duties when you sell access

Serving a model commercially usually keeps obligations even when the mark
says `allowed` or `restricted`:

- Keep the license file and any NOTICE or attribution text available to
  your users (a link on your listing works for most permissive licenses).
- `restricted` licenses: follow their conditions. Llama licenses need a
  separate license from Meta above 700M monthly active users, require the
  Acceptable Use Policy to bind your users, and ask for "Built with Llama".
  Gemma and OpenRAIL licenses require you to pass their use restrictions on
  to your users, usually in your terms of service.
- `agpl-3.0`: serving over a network can oblige you to offer the
  corresponding source.
- `forbidden`: do not charge for access. `--i-have-rights` exists for the
  case where you hold a separate commercial license; it does not change the
  license.
- `unknown`: read the license before listing anything.
- Quantizing or merging weights may count as a derivative. Check `-nd`
  licenses before serving a quantization you made yourself.

Again: these notes are not legal advice.

## 8. Troubleshooting

- `refusing to serve`: run `tensorseed verify <dir>` to see which file
  failed, then pull again.
- `this copy has N GGUF files; pick one with --file`: name the
  quantization to load.
- `llama.cpp is not installed` or `vLLM is not installed`: Tensorseed
  does not bundle the engines; install one as in
  [section 3](#3-install-an-inference-engine), then put it on `PATH` or
  set `inference.llama_server` or `inference.vllm`. `tensorseed doctor`
  shows what it finds.
- `check-endpoint` says `unsupported`: the runtime or proxy does not
  return `logprobs`. Such an offer cannot be logprob checked.
- `check-endpoint` says `inconclusive` with HTTP 503: the runtime is still
  loading the model; wait for `/v1/models` and rerun.
- `check-endpoint` fails your own honest server: calibrate the set with
  `calibrate-reference` on that server, and use the calibrated file. A
  fail across many challenges, or a high median, usually means a
  different file or model is answering.
- `check-endpoint` says `inconclusive` and the `revocation` status is
  `unreadable`, or `check-claim` says `inconclusive` with a `revocation`
  warning that it could not read revocations:
  `/.well-known/tensorseed/revocations.json` returned an
  error or something that is not a revocation list. Forward the path to
  the signing proxy unchanged, or let it return 404 when you have
  revoked nothing.
- `check-claim` fails `public_url`: `--public-url` in the claim must be
  the address buyers call, and the claim must be served from that
  address's `/.well-known/tensorseed/served-weights.json`.
- `did not list a model within 600s`: large models load slowly; raise
  `inference.ready_timeout_secs` or `--ready-timeout`, and read the
  runtime's own log lines above the error.
