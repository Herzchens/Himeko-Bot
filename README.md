# Himeko Bot

[![CI](https://github.com/Herzchens/Himeko-Bot/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Herzchens/Himeko-Bot/actions/workflows/ci.yml?query=branch%3Amain)

> A personal Discord bot in Rust: she reads chat aloud in voice channels, talks, follows game news and helps to organize matches. Vietnamese and English.
>
> **#J4F project, partially made with AI.**

This is V2, a rewrite. V1 stays in the history of `main` up to `1d9beeb`. See [Moving from V1](#moving-from-v1).

## What she does

- **Speech.** Reads messages in Vietnamese, English, Chinese, Japanese and Korean, also mixed in one message. Every person has their own voice and speed. Queue, pause, skip and an immediate `/shutup`; a dictionary of abbreviations; protection against floods.
- **Conversation.** Answers questions and mentions, explains, and summarizes channels on request. Functions of the bot give her facts, and whatever changes something needs a click by the person who asked.
- **Game bulletin.** Gift codes, news, events and free games from 39 sources for 27 games, sent to channels or to people. `/news sources` shows the state of every source and which games have none.
- **Matches.** Teams, captains, map bans, ready checks and VALORANT customs.
- **Community.** Polls, votes, suggestions, giveaways, greetings and a guide for newcomers.
- **Tools.** Time zones, random choices, text tools.

[All commands](docs/commands.md)

## Setup

You need Rust (the version in `rust-toolchain.toml` is installed by rustup), a C compiler, CMake, and a Discord application with the **Server Members** and **Message Content** intents. FFmpeg is not needed.

```bash
git clone https://github.com/Herzchens/Himeko-Bot.git
cd Himeko-Bot
cp config.example.yml config.yml   # fill in the token and your user ID
cargo run --release -- check-config
cargo run --release
```

Every option is explained in [`config.example.yml`](config.example.yml). Everything else is set with commands and kept in a SQLite database. `/reload` applies a changed file without a restart and says what still needs one.

At first only the owner may use speech and AI. `/add` opens both, or only one of them, for a person, `/access` sets finer rules.

### Who may do what

1. The bot owner may do everything.
2. A deny rule beats every allow rule.
3. A feature is open to all (blacklist mode) or only to allowed people (whitelist mode). Speech and AI are separate: `/bantts` does not affect AI, `/banai` does not affect speech.
4. Himeko never does for somebody what Discord does not let them do.

### Several voice channels at once

A Discord bot can only be in one voice channel of a server. `bot.instances` takes the tokens of up to nine further bots, ten with the main one. Each needs an application of its own, without privileged intents, and has to be invited; the log shows an invitation link when it connects. People go on using the commands of the main bot: `/join` picks a free one, and `/skip`, `/shutup` or `/247` act on the one in your channel. Settings, voices and the dictionary are shared, queues are not.

### Conversation

Conversations are off until you set `intelligence` and at least one provider: [Cloudflare Workers AI](https://developers.cloudflare.com/workers-ai/) on the Workers Free plan, [Kado](https://kado.so/docs), or any service with the chat completions interface of OpenAI, such as [Vireonix](https://vireonix.ai/docs), [FreeAI](https://www.freeai.com) or your own [FreeLLMAPI](https://github.com/tashfeenahmed/freellmapi). `config.example.yml` shows each of them.

For every request Himeko first drops the providers that may not get the kind of information in it, and then picks by abilities, remaining allowance, health, speed and quality. If one fails, the next is asked. If none may get it, nothing is sent. A provider that asks for payment is stopped until the configuration changes. Himeko trains no model herself; whether a provider does is a matter of its terms. Commands that control access, secrets or the bot itself are never offered to the model.

Himeko answers in the language of the question. `/language` only decides between Vietnamese and English.

With `intelligence.search` she can look things up on the web, through [Tavily](https://tavily.com) or [Exa](https://exa.ai), at most twice for a question and `daily_requests` times a day. The search service gets only the words she searches for, never who asked.

### Voices

| Provider | Voices | Notes |
|---|---|---|
| `gtts` | one per language | default |
| `edge` | male and female | falls back to `gtts` when it is refused, which was always the case on 2026-12-26 |

Both use unofficial interfaces of Google and Microsoft that may stop working at any time.

## Privacy

Messages are not stored, except what people ask Himeko to remember about them (`/memory list`). Questions to Himeko, with the few messages they need, go to the AI providers you configured, and only the kinds of information you allowed each of them, once whoever asks has accepted the terms (`/privacy terms`); texts read aloud go to the speech provider. `/privacy` shows and deletes what is kept about you, and keeps your messages out of other people's questions.

## Running it on a server

CI builds a Linux x86-64 binary for every commit (artifact `himeko-bot-linux-x86_64-<commit>`, kept for 14 days). Put it next to `config.yml`:

```ini
[Unit]
Description=Himeko
Wants=network-online.target
After=network-online.target

[Service]
User=himeko
WorkingDirectory=/opt/himeko
ExecStart=/opt/himeko/himeko-bot
Restart=on-failure
RestartSec=5
NoNewPrivileges=true
ProtectSystem=strict
ReadWritePaths=/opt/himeko

[Install]
WantedBy=multi-user.target
```

Himeko checks and copies her database once a day into `backups`. To restore, stop her and put a copy in the place of `himeko.db`. Remove `himeko.db-wal` and `himeko.db-shm` if they are there, because they belong to the old file.

## Moving from V1

Work in a new directory, so that V1 stays as it is:

```bash
./himeko-bot import-v1 /path/to/v1/config.yml --config config.yml
./himeko-bot check-config
```

This takes over the token, owner, allowed people, dictionary, fixed answers, voices and the log webhook, and prints what it did not take over. Stop V1 before you start V2, because both would answer with the same token. **To go back**, stop V2 and start V1 again; its files were only read.

Gone in V2: ranks, `/echo`, the console bridge, rotating voice status, Supertonic, VieNeu, and OpenAI-compatible speech. Gemini and Groq are no longer built in, but work as `compatible` providers. Roles and nicknames given by the rank feature are not touched.

## Development

| Path | Content |
|---|---|
| `crates/himeko-core` | decisions without Discord, network or storage |
| `crates/himeko-store` | SQLite, one transaction for each change |
| `src/registry.rs`, `src/commands` | one table of commands, for Discord and for the model |
| `src/speech`, `src/intelligence`, `src/bulletin`, `src/boards` | the features that keep running |
| `vendor/msedge-tts` | the pinned Edge client |

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`HIMEKO_WRITE_DOCS=1 cargo test the_list_of_commands` writes the command list again. Tests named `live_*` ask real services and only run when asked for with `--ignored`.

## License

[AGPL-3.0-only](LICENSE). If you run a changed version for others, offer them its source: set `repository` in `Cargo.toml`, and `HIMEKO_REVISION` while building, and `/info` links to it.
