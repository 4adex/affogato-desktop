---
name: affogato
description: Adds tasks to Affogato, the app on this computer that keeps the user's tasks and their context. Use when they ask to add, save, note or remember something "in Affogato", or to put something on their board or to-do list there, or ask what is on it.
---

# Affogato

Affogato keeps the user's tasks and the context around them. The `affogato` command writes to it directly, and an open window shows the change at once.

## Add a task

1. Run `affogato list`. It prints the user's roles, threads, people and open tasks.
2. Run `affogato add` once for each task:

```sh
affogato add 'Send the sponsor deck to Meera' --due 'tomorrow 17:00' --role Club --about 'Syntax Error' --effort 20
```

3. Tell the user what was added, using the line the command prints.

| Option | Use it when |
|---|---|
| `--due 'YYYY-MM-DD HH:MM'` | They gave a day or time. `today` and `tomorrow` work too. Without a time it is 18:00. |
| `--role NAME` | It clearly belongs to one of the listed roles. |
| `--about NAME` | It concerns a listed thread or person. Repeat it for several. |
| `--effort MINUTES` | They said how long it takes. |
| `--priority` | They said it is urgent or important. |
| `--notes TEXT` | They gave details that don't fit the title. |
| `--weekly N` | It repeats, N times a week. `--minutes` sets how long one sitting is. |

## Rules

- Keep the user's wording. Write the title as a short instruction: "Call the bank", not "User needs to call the bank".
- Set only what the user said or what plainly follows from it. Don't make up dates, efforts or priorities.
- Work out relative days ("Friday", "next week") from today's date before passing them.
- Put values in single quotes, so the shell leaves `$` and backticks alone.
- If the same task is already open, say so instead of adding it again.
- If the command fails, it says which names or values work. Fix the option and run it again. Nothing was added.
- Only `add` and `list` exist. Finishing, changing and removing tasks is done in the app.
- Don't open or edit the app's database yourself.
- If `affogato` isn't found, or the sandbox can't write to `~/.local/share/affogato-gpui`, tell the user and ask for access.
