<div align="center">

# Himeko

A self-hosted Discord companion that reads chat aloud, talks, and brings game news.

[![CI](https://github.com/Herzchens/Himeko-Bot/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Herzchens/Himeko-Bot/actions/workflows/ci.yml?query=branch%3Amain)
[![Stars](https://img.shields.io/github/stars/Herzchens/Himeko-Bot?label=Stars&color=5865F2)](https://github.com/Herzchens/Himeko-Bot/stargazers)
[![Rust](https://img.shields.io/badge/Rust-1.100.1-B7410E)](https://www.rust-lang.org/)
[![License](https://img.shields.io/github/license/Herzchens/Himeko-Bot?label=License&color=3B82F6)](LICENSE)

[Features](#-features) · [Install](#-installation) · [Access](#-who-may-do-what) · [Conversation](#-conversation) · [Voices](#-voices) · [Privacy](#-privacy) · [Commands](docs/commands.md) · [FAQ](#-faq) · [Issues](https://github.com/Herzchens/Himeko-Bot/issues)

</div>

Himeko is a Discord bot written in Rust. She reads messages aloud in voice channels, answers questions, follows game news and gift codes, and helps to organize matches. Version 2 is a complete rewrite: one program, one configuration file and one SQLite database, with Vietnamese and English interfaces.

> [!IMPORTANT]
> **V1 has reached its end of life.** It gets no fixes, security updates or help any more; support starts with V2. Its history stays in `main` up to `1d9beeb`. See [Moving from V1](#-moving-from-v1).

## Why Himeko

- **One process.** Speech, Discord voice, conversation and news run inside the bot. No FFmpeg, audio server or separate database.
- **Five languages in one message.** Vietnamese, English, Chinese, Japanese and Korean are told apart and read with a voice of their own.
- **Many AI services, one Himeko.** Each request goes to a service that may get that kind of information. If one fails or is slow, another is asked.
- **The program decides, not the model.** Access, secrets, limits and identity are checked in Rust. What the model proposes to change waits for a click, except a memory about the person who talks.
- **Up to 10 bot accounts** in one process, for as many voice channels of a server.

## ✨ Features

| | |
| --- | --- |
| **Speech** | A voice and speed for every person, queue, pause, skip and an immediate `/shutup`, a dictionary of abbreviations, 24/7 mode, protection against floods, commands of other bots left out |
| **Conversation** | Questions and mentions, pictures, explanations, summaries of channels, web search, personas and memories for each person |
| **Game bulletin** | Gift codes, news, events and free games from 39 sources for 27 games, sent to channels or to people |
| **Matches** | Teams, captains, map bans, ready checks and VALORANT customs |
| **Community** | Polls, votes, suggestions, giveaways, greetings and a guide for newcomers |
| **Tools** | Time zones, random choices and text tools |
| **Administration** | Allow and deny rules for people, roles, features and commands; settings that can be exported and imported |

`/news sources` shows the state of every source and which games have none. [All commands →](docs/commands.md)

## 📦 Installation

### Requirements

- A Discord application with the **Server Members** and **Message Content** intents.
- Outbound HTTPS and WebSocket connections, and UDP for voice. No port has to be opened.
- To build: Git, [rustup](https://rustup.rs) (it installs the version in `rust-toolchain.toml`), a C compiler and CMake.

There are no release packages yet. Build from source, or take the Linux x86-64 program that [CI](https://github.com/Herzchens/Himeko-Bot/actions/workflows/ci.yml?query=branch%3Amain) makes for every commit (`himeko-bot-linux-x86_64-<commit>`, kept for 14 days, needs a GitHub login).

### 1. Create your Discord application

1. Open the [Discord Developer Portal](https://discord.com/developers/applications) and select **New Application**.
2. Under **Bot**, reset the token and copy it. Discord shows it only once.
3. In the same place, switch on **Server Members Intent** and **Message Content Intent**.
4. Under **Installation**, add the scopes `bot` and `applications.commands`, and the permissions View Channels, Send Messages, Embed Links, Attach Files, Read Message History, Connect and Speak. Move Members is only needed to move teams. Administrator is not needed.
5. Open the install link and choose your server.

### 2. Configure and run

```bash
git clone https://github.com/Herzchens/Himeko-Bot.git
cd Himeko-Bot
cp config.example.yml config.yml
```

Fill in the two values that are required:

```yaml
bot:
  token: "YOUR_DISCORD_BOT_TOKEN"
  owner_id: 123456789012345678 # your own Discord user ID
```

```bash
cargo run --release -- check-config
cargo run --release
```

Never share the token or commit `config.yml`. Every option is explained in [`config.example.yml`](config.example.yml); everything else is set with commands. `/reload` applies a changed file without a restart and says what still needs one.

### 3. Your first commands

| Command | What it does |
| --- | --- |
| `/join` | Himeko comes to your voice channel and reads messages |
| `/add` | Lets somebody use speech, AI or both |
| `/gender` and `/speed` | Your own voice |
| `/news codes` | Gift codes that still work |
| `/help` | The commands you can use |

### Running continuously on Linux

Put the program next to `config.yml` in `/opt/himeko`, which belongs to a user of its own:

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

Once a day Himeko checks her database and puts a copy into `backups`. To restore one, stop her and put the copy in the place of `himeko.db`. Remove `himeko.db-wal` and `himeko.db-shm` if they are there, because they belong to the old file.

## 🔑 Who may do what

At first only the owner may use speech and AI. `/add` opens both, or one of them, for a person; `/mode` opens them for everybody; `/access` sets finer rules.

1. The bot owner may do everything.
2. A deny rule beats every allow rule.
3. A feature is open to all (blacklist mode) or only to allowed people (whitelist mode). Speech and AI are separate: `/bantts` does not affect AI, `/banai` does not affect speech.
4. Himeko never does for somebody what Discord does not let them do.

### Several voice channels at once

A Discord bot can only be in one voice channel of a server. `bot.instances` takes the tokens of up to nine further bots, ten with the main one. Each needs an application of its own, without privileged intents, and has to be invited; the log shows an invitation link when it connects. People go on using the commands of the main bot: `/join` picks a free one, and `/skip`, `/shutup` or `/247` act on the one in your channel. Settings, voices and the dictionary are shared, queues are not.

## 💬 Conversation

Conversations are off until you set `intelligence` and at least one provider: [Cloudflare Workers AI](https://developers.cloudflare.com/workers-ai/) on the Workers Free plan, [Kado](https://kado.so/docs), or any service with the chat completions interface of OpenAI, such as [Vireonix](https://vireonix.ai/docs), [FreeAI](https://www.freeai.com) or your own [FreeLLMAPI](https://github.com/tashfeenahmed/freellmapi). `config.example.yml` shows each of them.

For every request Himeko first drops the providers that may not get the kind of information in it, and then picks by abilities, remaining allowance, health, speed and quality. If one fails, the next is asked. If none may get it, nothing is sent. A provider that asks for payment is stopped until the configuration changes. Himeko trains no model herself; whether a provider does is a matter of its terms. Commands that control access, secrets or the bot itself are never offered to the model.

Himeko answers in the language of the question. `/language` only decides between Vietnamese and English.

With `intelligence.search` she can look things up on the web, through [Tavily](https://tavily.com) or [Exa](https://exa.ai), at most twice for a question and `daily_requests` times a day. The search service gets only the words she searches for, never who asked.

Services are chosen by what you allow them to get. [`config.example.yml`](config.example.yml) lists the kinds of information and shows every service.

## 🔊 Voices

| Provider | Voices | Notes |
|---|---|---|
| `gtts` | one per language | default |
| `edge` | male and female | falls back to `gtts` when it is refused, which was always the case on 2026-12-26 |

Both use unofficial interfaces of Google and Microsoft that may stop working at any time.

## 🔒 Privacy

- **AI providers** get questions to Himeko with the messages they need, and only the kinds of information you allowed each of them. Whoever asks has to accept the terms first (`/privacy terms`).
- **Speech providers** get the texts that are read aloud.
- **Search services** get the search terms, never who asked.
- **Memories** are what people ask Himeko to remember, and what she notes about them in a conversation. `/memory list` shows them.
- **Questions and answers are not stored by default.** The owner of a bot can keep them for some days (`keep_conversations_days`) or have them shown in a channel (`logging.conversation`), to find out where the AI goes wrong. If you switch one on, tell the people who use your bot, and let only people you trust read that channel. Messages there stay until somebody deletes them.

`/privacy view` shows what is kept about you, `/forget` deletes your conversations, `/privacy delete` deletes your data, and `/privacy hide` keeps your messages out of other people's questions.

## 🚚 Moving from V1

Work in a new directory, so that V1 stays as it is:

```bash
./himeko-bot import-v1 /path/to/v1/config.yml --config config.yml
./himeko-bot check-config
```

This takes over the token, owner, allowed people, dictionary, fixed answers, voices and the log webhook, and prints what it did not take over. Stop V1 before you start V2, because both would answer with the same token. **To go back**, stop V2 and start V1 again; its files were only read.

Gone in V2: ranks, `/echo`, the console bridge, rotating voice status, Supertonic, VieNeu, and OpenAI-compatible speech. Gemini and Groq are no longer built in, but work as `compatible` providers. Roles and nicknames given by the rank feature are not touched.

## 🛠 Development

```mermaid
flowchart TD
    D[Discord] --> G[Gateway]
    G --> P{Access rules}
    P --> C[Commands]
    P --> S[Speech]
    P --> I[Intelligence]
    I --> H[Checks of question and answer]
    H --> R[Provider router]
    H --> C
    S --> V[Voice channel]
    B[Game bulletin] --> D
    C --> Q[(SQLite)]
    I --> Q
```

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

For a change, run these checks before you open a pull request; [CI](.github/workflows/ci.yml) runs them for every commit.

## 🩺 Troubleshooting

| Problem | What to check |
| --- | --- |
| The bot does not start | `himeko-bot check-config` says which value is wrong |
| Commands are missing | The scope `applications.commands`; `/help` shows only what you may use |
| She does not read messages | Message Content Intent, `/join`, and whether the channel is excluded (`/speech include`) |
| She does not join or speak | The permissions Connect and Speak, and UDP on the host |
| Somebody may not use a command | `/access check` says which rule decides |
| She does not answer questions | `intelligence.enabled`, a provider that may get the request, `/diagnostics` |
| A game has no news | `/news sources` |

[Open an issue](https://github.com/Herzchens/Himeko-Bot/issues) for problems with V2 that you can reproduce, with the commit, the system, the steps and the log lines. Leave out tokens, keys, webhook addresses and your configuration. Do not describe a security problem in public; look for private reporting in the [Security tab](https://github.com/Herzchens/Himeko-Bot/security) or contact the maintainer.

## ❔ FAQ

<details>
<summary>Is V1 still supported?</summary>

No. Only V2 is. `import-v1` takes your settings over.

</details>

<details>
<summary>Do I need an AI provider?</summary>

No. Conversations are off at first. Speech, game news, matches and the community commands work without one.

</details>

<details>
<summary>Does Himeko train a model on what I write?</summary>

Himeko trains none. Whether the service that answers does is a matter of its terms, so read them before you allow it more than questions.

</details>

<details>
<summary>Is what she says true?</summary>

Not always. She looks current facts up when a search service is set, and leaves out dates, numbers and places that no source says. Language models still make mistakes, so check what matters.

</details>

<details>
<summary>Can she be in two voice channels of a server?</summary>

Yes, with a bot account for each. See [Several voice channels at once](#several-voice-channels-at-once).

</details>

## Credits

Developed by [Herzchens](https://github.com/Herzchens), with thanks to the maintainers of Serenity, Songbird, Symphonia, Tokio, reqwest, rusqlite and msedge-tts. Her sister [Serenya](https://github.com/Herzchens/Serenya-Bot) plays the music.

## License

[AGPL-3.0-only](LICENSE). If you run a changed version for others, offer them its source: set `repository` in `Cargo.toml`, and `HIMEKO_REVISION` while building, and `/info` links to it.
