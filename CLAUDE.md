# eve-rs

A multithreaded EVE Online server in Rust for one fixed client build, 3724492. It's a long-term
project: slow and steady, clean and concise. The goals are 15,000 bots, windows that open fast no
matter how busy the server is, and a server that doesn't crash.

## Working together

- Build one step at a time, then stop for review. Don't start the next step unasked.
- Before each group of related edits, write a short paragraph in chat: what changes and why, in
  plain words.
- Change files with Edit so every change opens in the diff view. For a new file, create a one-line
  placeholder, read it, then edit it.
- The user runs every build, release, server, client, Docker and data run. Give the command and
  what to look for. Tests, clippy and fmt are fine to run.
- Suggest commit commands, don't run them. Never push, and leave `git push` out of suggestions.
- One branch per phase. A phase ends with testing, cleanup and a profiling report.
- Say what was tested and what wasn't. Passing tests don't prove that it works in the client.

## Layout

- `crates/server`: the server. In its `src/`:
  - `services/`: what the client calls once it's logged in, one file or folder per client service
  - `characters/`: who's in the game, and what's saved about them
  - `chat/`: the chat server
  - `launcher/`: what the launcher asks the server for
  - `side_servers/`: the client's web requests, pictures, feature flags and gateway
  - directly in `src/`: connections, handshake, packets, calls, sessions, database and items
- `crates/wire`: the client's message format, encoding and decoding
- `crates/static-data`: the game data the server reads. `crates/sde` reads CCP's export, and
  `tools/convert` turns it into that data
- `crates/dogma`: the stats of ships, modules and skills
- `crates/config`: settings, shared by the server, launcher, start and patcher
- `crates/launcher`: the launcher, with its page in `ui/`
- `crates/launch`: starting the client safely, and its firewall rules
- `crates/patch`: what changes in the client's files. `tools/patcher` is the command for it
- `crates/password`: the client's password hash
- `tools/`: also `start`, and `probe`, `scale` and `wiretap` for testing
- `docs/profiling/`: how to measure. `release/`: what goes in a release

## Code style

Write idiomatic Rust, and keep it readable.

- The form with fewer lines is usually the better one. It isn't when it has to be read twice to
  follow it: no dense one-liners, no clever tricks, no generics or traits just to look idiomatic.
- Use what the language offers where it fits: `?`, `let ... else`, `if let ... && ...`, match
  guards, `matches!`, iterators, and the `Option` and `Result` methods.
- Use `match` when there are several cases to handle, not to unwrap a single value.
- Return early instead of nesting.
- Let types rule out mistakes: an enum instead of several bools, a type of its own for an ID that's
  easy to mix up.
- Borrow instead of cloning where it's simple to.
- Split an iterator chain into named steps, or use a loop, once it's hard to follow.
- Put a blank line before and after a statement that spans several lines.
- List all `pub mod` lines first, then the `mod` lines, with a blank line between the two groups.
  Without the blank line, `cargo fmt` mixes them again.
- Use plain, full names: `seen_before`, not `known`.
- Follow clippy's suggestions.
- Older code uses `match` for nearly everything. Update it when working on it, not all at once.
- No abstraction until two places need it. Remove unused code instead of keeping it for later.

## Comments and text

- Few comments. Write one only for a fact the code can't show, such as what the client expects.
- Comments, logs and errors state facts: the fact first, then what to do. Not conversational, not
  corporate. "discarded", not "thrown away". "doesn't exist", not "isn't there".
- Error reasons are lowercase, since they follow another message. Text that players see in the
  client is a full sentence.
- No explaining text in the UI. Labels, buttons and states should make it clear. Ask before adding
  an explanation. Error messages are still shown.
- Code never names EveJS, in comments, names, tests or messages. The README and `notes/` can.

## Files

- File length counts the code without its tests. Past 500 lines, look for a split by
  responsibility. If there isn't a natural one, leave the file whole and say so. Never go over
  1,000. `long-files.txt` lists the older ones that are. Don't add to it.
- Splitting `foo.rs` makes a folder: `foo/mod.rs` with the parts inside. Never add a sibling
  such as `foo_parts.rs`.
- Before creating a file, check which folder owns it. A new file directly in `src/` needs a
  reason, given in chat.
- Group files by purpose. Once 3 files in `src/` belong together, suggest a folder. Moves get
  their own commit, with no behavior changes. No `utils` or `helpers`.
- Keep submodules private. `mod.rs` exposes only what's used outside the folder.
- Tests go at the end of the file they test, not in a file of their own.
- Files in `services/` are named after the client's service.
- Settings are JSON files in `config/`. Changing the `config` crate means rebuilding the server,
  launcher, start and patcher.

## Staying up

- Everything from a client is untrusted, including character IDs and lengths. Bad input gets an
  error answer. It never crashes the server and never affects another player.
- No `unwrap`, `expect` or `panic!` outside tests. Clippy refuses them.
- Indexing, slicing and arithmetic can panic too. Use `get`, `checked_sub` and similar when the
  value comes from outside. Clippy's `indexing_slicing`, `string_slice` and
  `arithmetic_side_effects` find them, and only count as enforced once they're in `Cargo.toml`.
- Report errors, don't swallow them. Say what failed and for whom.
- Changes that belong together are saved in one database transaction. Items and ISK must never be
  duplicated or lost when something fails halfway.
- Every list, map, queue and cache that grows needs something that shrinks it: a limit, or cleanup
  when the player leaves. Name it when adding one.
- An unanswered call can break the client or make it wait 10 seconds. Find out what the client does
  with the answer before choosing one. Don't guess.

## Staying fast

- Hold locks briefly. Never hold one across an `await`, a database call or a loop over all players.
- Keep slow work off the threads that answer players.
- Ask what happens with 15,000 players. Work done per player per tick, or that compares every
  player with every other, needs a better design.
- Load game data once and share it. Don't copy it per player.
- Don't log what repeats while nothing happens.
- Measure before optimizing. See `docs/profiling/routine.md`.

## Never commit or share

- `recordings/`, `config/`, `.env` and databases. They hold logins, sign-in keys and private keys.
  Never print a password hash, sign-in key, login code or private key either.
- CCP's material: game files, art, logos, the SDE, `static.db` or decompiled client code. We ship
  the patch recipe, never the files. Test data is made up.

## Before a step is done

1. Run `powershell -ExecutionPolicy Bypass -File check.ps1`.
2. Read the whole diff again. Look for repeated code, unclear names and anything left over.
3. Check it against "Staying up" and "Staying fast".
4. New behavior has a test, including one with bad input.
5. Fix small problems found nearby in a separate commit, and mention them. List larger ones for the
   phase's cleanup.
6. List any files added to `src/` and why they don't belong in a folder.
7. Give the user the build command, what to test, and a commit command.

When the user corrects something that will come up again, suggest a line for this file.
