# Affogato for Linux

Affogato keeps track of what you are doing, and why. Other AI apps do things for you; this one keeps the context. You jot things down the way they come; it turns them into tasks, keeps track of the threads and people around them, and shows one calm board with the reason each thing is there.

It runs on your computer. Tasks live in a local SQLite file and your notes are plain Markdown. There is no account and no server.

![A note becoming tasks and context, waiting for a yes](docs/images/review.png)

## What it does

- **Today**: one ranked board across everything you do. Each task says why it's there: "Due in 4 hours", "Has been sitting for 6 days".
- **Jot it down**: "Demo day moved to the main hall. Fix the login bug, then send Maya the slides by Thursday 5pm" becomes two tasks, and Demo day gets its new room. Nothing is saved until you accept it, and Undo takes it back.
- **Context**: threads for what's going on and the people in it, with dates and short facts. When a fact changes, the old one stays under "Earlier".
- **What now**: say you have 15 minutes, and see what fits.
- **Week**: long-term things get a few sessions a week, so they don't get crowded out.
- **From any AI agent**: `affogato add 'Book the train' --due 'tomorrow 18:00'` works from a terminal, a script, Claude Code or Codex. The task appears in the open window at once.

![A thread with its facts, dates and tasks](docs/images/context.png)

## Install

Needs a 64-bit PC, Linux from 2022 or newer (glibc 2.35), and a graphics driver with Vulkan. Tested on Ubuntu 22.04 and 24.04, and Debian 12, under X11 and Wayland.

**Ubuntu, Debian, Mint, Pop!_OS**: download the `.deb` from Releases, then:

```sh
sudo apt install ./affogato_0.1.0_amd64.deb
```

**Other distributions**: download the `.tar.gz`. This installs for your user only, and `./install.sh --remove` takes it out again:

```sh
tar xzf affogato-0.1.0-linux-x86_64.tar.gz
cd affogato-0.1.0-linux-x86_64
./install.sh
```

## AI is optional

Without a model, everything works except sorting notes: what you type becomes a plain task.

To turn it on, open Settings, AI. Use your own key for Anthropic, OpenAI or OpenRouter, or a model on your own machine through Ollama, LM Studio or anything OpenAI-compatible. The key is kept in your system's keyring.

What gets sent, and only to the model you chose:

- **When you add a note**: the note, your roles, and up to 16 threads and people it might be about, with their facts and open tasks. The review lists which ones.
- **For the notes on your board**: the titles, roles and reasons of tasks that are new or changed.
- **Once a night**: threads and people that may be duplicates or need a summary.

Finding what a note is about happens on your computer, with a small word model that ships with the app. It works best in English.

Results depend on the model. With a small, cheap one (DeepSeek V4 Flash), 21 of 23 [test notes](tests/model/cases.txt) came out right, in about 13 seconds each and for less than a tenth of a cent.

## Use it from an AI agent

The `affogato` command adds and lists tasks. A skill in [`skills/affogato`](skills/affogato/SKILL.md) teaches an agent when to use it. Copy it to `~/.claude/skills/` for Claude Code or `~/.codex/skills/` for Codex, then ask: "add call the bank tomorrow at 5 in affogato".

Agents can only add and list. Finishing, changing and removing tasks stays with you.

## Your data

Everything is in `~/.local/share/affogato-gpui/`: `affogato.sqlite3`, and one Markdown file per task in `tasks/`. To back up, quit the app and copy the folder. Uninstalling doesn't touch it.

## Not there yet

- Email. Affogato doesn't read your inbox.
- Reminders and notifications.
- Sync, Mac and Windows.

## Build it

See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## License

[AGPL-3.0](LICENSE). Bundled fonts, icons and the word model have their own licenses in [`licenses/`](licenses).
