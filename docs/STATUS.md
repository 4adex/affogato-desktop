# Status of the port

This app started as a port of the Affogato web app, which is its specification. Omitted features are pending ports, not removed product requirements.

| Existing area | This app |
| --- | --- |
| Today | Ranked tasks and goal sessions, role filters, day summary, template reasons |
| Task actions | Done/Undo, Snooze, Pin, Priority, Edit, Remove |
| What now | 15/30/60/90-minute windows, same urgent/fit/unknown selection ordering |
| Weekly goals | Create, edit, turn back into a task, log minutes, skip today, pause/resume, finish, weekly progress |
| Roles | Add, rename, color, priority 1–5, remove. Structured role context |
| Task notes | Multi-line Markdown notes in the edit form |
| Week | Day marks, four-week history, smaller-target offer. Notifications pending |
| Today summaries | AI commentary with template fallback, Around you |
| Ranking | Source weights, goal pressure, role neglect, work hours. Context-date urgency |
| Capture review | AI parsing, review queue, accept or reject per item, Undo, plain-task fallback |
| Context | Threads, people, dates, pointers, links and backlinks, lifecycle, archive, merge suggestions, summaries. "From email" pending with Gmail |
| Inbox / Gmail | Inbox shows merge suggestions only. Connections, polling, extraction, confirmation and feedback pending |
| Settings | Work hours, week start, morning board time, tone notes, model and key, themes, text size, roles. Timezone and connections pending |
| Onboarding | All five steps, Skip setup. Connect Gmail is shown but unavailable until Gmail is ported |
| Accounts / Admin / Mobile | Sign-in, signup controls, invites, mobile and push pending |

## Known differences

Goals can be edited in full and turned back into tasks, and Context's list replaces the sidebar instead of sitting next to it; the web app does neither. Dates and times are typed (`YYYY-MM-DD`, `HH:MM`). Skip for today hides the goal until tomorrow. "Keep N" hides the smaller-target offer for the rest of the week.

OpenRouter as its own option, the top bar icon, the `affogato` command, replaced facts and links by meaning are additions.
