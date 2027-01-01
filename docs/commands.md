# Commands

This list is made from the command table by a test. Options in `[ ]` may be left out.

- **Everyone**: whoever may use the feature.
- **Server**: people with the Manage Server permission.
- **Owner**: the owner of the bot.

## Speech

| Command | What it does | For |
|---|---|---|
| `/join` | Join your voice channel and read messages | Everyone |
| `/leave` | Leave the voice channel | Everyone |
| `/shutup` | Silence now: stop and drop everything waiting | Everyone |
| `/shut` | Same as /shutup | Everyone |
| `/skip` | Skip the message being read | Everyone |
| `/pause` | Pause reading | Everyone |
| `/resume` | Continue reading | Everyone |
| `/clear` | Drop what is waiting, finish the current message | Everyone |
| `/queue` | See the messages waiting to be read | Everyone |
| `/say text` | Read a text aloud in the voice channel | Everyone |
| `/gender voice` | Choose the voice for your messages | Everyone |
| `/speed [speed]` | How fast your messages are read, 0.25 to 2.00 | Everyone |
| `Message menu: Read Aloud` | Read Aloud | Everyone |
| `/vt list` | See the dictionary | Everyone |
| `/prefix list` | See the skipped prefixes | Everyone |

## Intelligence

| Command | What it does | For |
|---|---|---|
| `/ask question [picture] [private]` | Ask Himeko | Everyone |
| `/whisper question [picture]` | Ask Himeko in private | Everyone |
| `/forget` | Forget what you just told Himeko | Everyone |
| `/memory add content [reason]` | Have Himeko always remember something about you | Everyone |
| `/memory list` | See what Himeko remembers about you | Everyone |
| `/memory remove id` | Delete something Himeko remembers about you | Everyone |
| `/memory clear` | Delete everything Himeko remembers about you | Everyone |
| `/persona [name] [style]` | Choose how Himeko behaves and words things with you | Everyone |
| `/roleplay role` | Have Himeko play your girlfriend or boyfriend until the day ends (18+) | Everyone |
| `/usage` | Your AI use today | Everyone |

## Assistance

| Command | What it does | For |
|---|---|---|
| `/explain [text] [picture] [style]` | Explain a text or picture | Everyone |
| `/summarize [hours] [catchup] [channel] [channel2] [channel3] [focus] [text]` | Summarize channels, threads or a text | Everyone |
| `Message menu: Ask Himeko` | Ask Himeko | Everyone |
| `Message menu: Explain` | Explain | Everyone |
| `Message menu: Summarize` | Summarize | Everyone |
| `Message menu: Teach` | Teach | Everyone |

## Receptionist

| Command | What it does | For |
|---|---|---|
| `/greeting set which channel [text]` | Set the welcome or goodbye text | Server |
| `/greeting off which` | Switch a greeting off | Server |
| `/greeting preview which` | See it with yourself | Server |
| `/onboarding enable enabled` | Switch the newcomers' guide on | Server |
| `/onboarding rules channel` | Choose the channel with the rules | Server |
| `/onboarding channel channel [text]` | Describe a channel in the guide | Server |
| `/onboarding smart enabled` | Answer newcomers from the server's documents | Server |
| `/start [question]` | The newcomers' guide | Everyone |

## Community

| Command | What it does | For |
|---|---|---|
| `/poll create question options [duration] [multiple] [role]` | Start a poll with buttons | Everyone |
| `/poll native question options [hours] [multiple]` | Start one of Discord's own polls | Everyone |
| `/poll close id` | End a poll | Everyone |
| `/vote create question [duration] [quorum] [approval] [role]` | Start a yes or no vote | Everyone |
| `/vote close id` | End a vote | Everyone |
| `/suggest text` | Suggest something for this server | Everyone |
| `/suggestion channel [channel]` | Choose where suggestions go | Server |
| `/suggestion status id status [feedback]` | Decide on and answer a suggestion | Server |
| `/giveaway start prize duration [winners] [role]` | Start a giveaway | Server |
| `/giveaway end id` | Draw the winners now | Everyone |
| `/giveaway reroll id [count]` | Draw somebody else | Everyone |

## Game bulletin

| Command | What it does | For |
|---|---|---|
| `/news latest [game] [category]` | The latest game news | Everyone |
| `/news codes [game]` | Gift codes that still work | Everyone |
| `/news calendar [game]` | What ends soon | Everyone |
| `/news subscribe [game] [category] [delivery]` | Follow game news for yourself | Everyone |
| `/news unsubscribe [game] [category]` | Stop following | Everyone |
| `/news subscriptions` | What you follow | Everyone |
| `/news private enabled` | Only get news as direct messages | Everyone |
| `/news sources` | Sources, their health and delays | Everyone |
| `/bulletin add channel [game] [category] [delivery]` | Send game news to a channel | Server |
| `/bulletin remove [game] [category]` | Stop sending the news of a game | Server |
| `/bulletin list` | What this server gets | Server |

## Gaming

| Command | What it does | For |
|---|---|---|
| `/makecustom [voice] [add] [without] [limit] [apart] [series]` | Set up a VALORANT custom match | Everyone |
| `/match create game [mode] [teams] [sizes] [voice] [add] [without] [apart] [series]` | Set up a match in any game | Everyone |
| `/match player id user action [team]` | Change one player of a match | Everyone |
| `/match apart id first second` | Keep two players in different teams | Everyone |
| `/match exclude id [maps]` | Leave maps out of this match | Everyone |
| `/match move id first second` | Move the teams to voice channels | Everyone |
| `/match close id` | Close a match | Everyone |
| `/maps list game` | See the maps of a game | Everyone |
| `/maps random game [series] [without]` | Choose random maps | Everyone |
| `/maps set game [maps]` | Set the maps of a game | Server |

## Utilities

| Command | What it does | For |
|---|---|---|
| `/ping` | Measure the connection to Discord | Everyone |
| `/info` | About Himeko | Everyone |
| `/help` | The commands you can use | Everyone |
| `/language language` | The language Himeko answers you in | Everyone |
| `/privacy view` | See what Himeko stores about you | Everyone |
| `/privacy terms` | Read, accept or withdraw from the AI terms | Everyone |
| `/privacy hide hide` | Keep your messages out of other people's AI questions | Everyone |
| `/privacy delete` | Delete what Himeko stores about you | Everyone |
| `/time now [zones]` | The time here and elsewhere | Everyone |
| `/time convert time zones [from]` | Convert a time to other zones | Everyone |
| `/time zone [zone]` | Choose your time zone | Everyone |
| `/random number [from] [to]` | A random number | Everyone |
| `/random choice items [count]` | Choose something; add =number to weight it | Everyone |
| `/random shuffle items` | Shuffle a list | Everyone |
| `/random member [count]` | Choose from your voice channel | Everyone |
| `/text count text` | Count words, characters, lines and bytes | Everyone |
| `/text convert operation text` | Case, encodings, JSON, hashes | Everyone |
| `/text compare first second` | Whether two texts are the same | Everyone |

## Administration

| Command | What it does | For |
|---|---|---|
| `/access allow [user] [role] [feature] [command] [scope] [server_id]` | Allow a feature or command | Server |
| `/access deny [user] [role] [feature] [command] [scope] [server_id]` | Deny a feature or command; beats every allow | Server |
| `/access remove [user] [role] [feature] [command] [scope] [server_id]` | Remove an allow or deny rule | Server |
| `/access list [scope]` | List the rules | Server |
| `/access check user` | See what a person may use, and why | Server |
| `/access mode feature mode [scope]` | Choose whether a feature is open or closed by default | Server |
| `/access reset` | Remove every rule here, bans included, and reopen every restricted feature | Server |
| `/add user [feature]` | Let a person use speech, AI or both | Owner |
| `/mode mode [feature]` | Open speech and AI to everybody, or only to those who are allowed | Owner |
| `/remove user [feature]` | Take access to speech, AI or both back | Owner |
| `/settings show` | Show this server's settings | Server |
| `/settings language language` | This server's default language | Server |
| `/settings feature feature enabled` | Switch a feature on or off | Server |
| `/settings export` | Get the settings as a file, without secrets | Server |
| `/settings import file` | Replace the settings with an exported file | Server |
| `/settings reset` | Restore the default settings | Server |
| `/server list` | The servers Himeko is in | Owner |
| `/server show server_id` | Look at one server | Owner |
| `/server forget server_id` | Delete everything stored about a server | Owner |
| `/leaveguild [server_id]` | Leave a server | Owner |
| `/reload` | Load configuration, dictionary and rules again | Owner |
| `/diagnostics` | The state of the bot | Owner |
| `/bantts user [everywhere]` | Mute somebody for speech: their messages are not read aloud | Server |
| `/unbantts user [everywhere]` | Lift a speech ban | Server |
| `/pardon user` | Clear somebody's speech penalties | Owner |
| `/vt add word meaning` | Add or change how a word is read | Owner |
| `/vt remove word` | Remove a word from the dictionary | Owner |
| `/prefix add prefix` | Skip other bots' commands with this prefix | Server |
| `/prefix remove prefix` | Read messages with this prefix again | Server |
| `/prefix scan` | Find prefixes in recent messages here | Server |
| `/speech input mode` | Choose which channels are read | Server |
| `/speech link channel` | Also read a text channel | Server |
| `/speech unlink channel` | Stop reading a text channel | Server |
| `/speech exclude [channel]` | Never read a channel, such as the one for staff | Server |
| `/speech include [channel]` | Allow an excluded channel to be read again | Server |
| `/speech names mode [silence]` | When to say who wrote a message | Server |
| `/speech limit characters` | Longest message in characters, 0 for no limit | Server |
| `/speech voice voice` | This server's default voice | Server |
| `/speech commands announce` | Announce commands instead of skipping them | Server |
| `/247 [enabled]` | Keep Himeko in the voice channel even when it is empty | Server |
| `/speech rejoin enabled` | Return after a lost connection or a restart | Server |
| `/banai user [everywhere]` | Ban somebody from AI | Server |
| `/unbanai user [everywhere]` | Lift an AI ban | Server |
| `/conversation teasing enabled` | Let Himeko be cheeky in this server | Server |
| `/conversation mode mode` | When Himeko speaks up | Server |
| `/conversation open channel` | Let Himeko speak up in a channel | Server |
| `/conversation close channel` | Himeko only answers when addressed there | Server |
| `/conversation instructions [text]` | This server's own tone and topics | Server |
| `/knowledge add name [text] [file]` | Teach Himeko a document of this server | Server |
| `/knowledge link name url` | Use a public web page as a document | Server |
| `/knowledge refresh` | Load the linked pages again | Server |
| `/knowledge remove name` | Remove a document | Server |
| `/knowledge list` | See the documents | Server |
| `/time server [zone]` | Choose the server's time zone | Server |
