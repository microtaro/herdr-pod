# Herdr Pod 0.1.16

**English** · [日本語](README.ja.md)

**New in 0.1.16** · Agents wait until you answer a permission request or a question, and what they say while working stays in the chat. A chat that hits a usage limit continues by itself after the reset. [Upgrade instructions](#upgrade-to-0116)

**Give each AI bot a role, bring the team into a group chat and share work in [Herdr Desktop](https://github.com/herdrdev/herdr-app) for Windows.**

Herdr Pod is an independent mod. We aim to reproduce the ideas and inner workings of [Orca Bots](https://github.com/stablyai/orca) as faithfully as possible in Herdr. That includes the interface, how bots remember things, how they talk to one another and how they hand work to Workers.

The name is a tribute to Orca Bots. A group of orcas is called a pod. Thank you to the Orca team for sharing your designs, code and expressive cast of bots.

[Website](https://microtaro.github.io/herdr-pod/) · [Release history](https://microtaro.github.io/herdr-pod/#changes) · [Memory use and response time](https://microtaro.github.io/herdr-pod/#performance) · [Bot settings](site/images/en/faces.png) · [Assign work](site/images/en/assign.png) · [Task details](site/images/en/task.png)

![Four bots discuss a focus timer. Their tasks and pending decisions are visible on the right.](site/images/en/group.png)

Captured in Herdr on Windows with Herdr Pod 0.1.0. The mod’s controls are in Japanese. The conversations and tasks are fictional examples.

## What you can do

- **Work with one bot.** Give it a role, AI tool, skills and memory. Keep a home chat and open separate conversations for individual tasks.
- **Bring a team together.** Ask everyone or address individual bots by name. Bots can ask one another questions, wait for answers and pass work along.
- **Delegate to Workers.** Connect a Git repository and start a Worker in its own branch and working directory. Set the order of work, review requests for approval and schedule tasks.
- **See multiple hosts in one sidebar.** Switch between Windows, WSL and machines registered with hc. Send a GitHub issue or pull request to a bot.

The interface runs in Herdr on Windows. Rust and [herdr-core (hc)](https://github.com/herdrdev/herdr-core) run the conversations and Workers on each host. You can use Herdr Pod without installing Orca.

## Release history and differences from Orca Bots

**External integrations are partial.** Herdr Pod uses the GitHub CLI on each execution host. Orca Cloud account sharing and invitations, instant delivery via the GitHub App, and dedicated integrations for Slack, Linear, Discord and Google are unavailable. You can invite bots from other registered hosts to a group or send them work through hc.

| Herdr Pod | Orca reference and release date (JST) | What we adopted |
| --- | --- | --- |
| [0.1.16](https://github.com/microtaro/herdr-pod/compare/v0.1.15...v0.1.16) · Jan 2, 2027 | [1.4.329](https://github.com/stablyai/orca/tree/v1.4.329) · Dec 31, 2026 | Permission requests, questions and plan approvals that wait for your answer. Messages written during work, failure notifications and automatic continuation after a usage limit. Codex plan text, goal turns, questions that do not pause work, MCP permissions and forms, and Antigravity questions. Recovery when only the terminal ends. |
| [0.1.15](https://github.com/microtaro/herdr-pod/compare/v0.1.14...v0.1.15) · Jan 2, 2027 | [1.4.329](https://github.com/stablyai/orca/tree/v1.4.329) · Dec 31, 2026 | Fixes for answers that Claude gives after background work, including interrupting them, rewinding, switching to plan mode, and receiving them in groups and Workers. In a group, permission requests from background work are declined without a prompt. |
| [0.1.14](https://github.com/microtaro/herdr-pod/compare/v0.1.13...v0.1.14) · Jan 2, 2027 | [1.4.329](https://github.com/stablyai/orca/tree/v1.4.329) · Dec 31, 2026 | Session search, workspace switching and cleanup, and guides to Worker delegation and recovery. Full-text search is opt-in per host. Cleanup requires confirmation for each worktree. |
| [0.1.13](https://github.com/microtaro/herdr-pod/compare/v0.1.12...v0.1.13) · Jan 1, 2027 | [1.4.329](https://github.com/stablyai/orca/tree/v1.4.329) · Dec 31, 2026 | Skill selection and rediscovery, bot and Worker guides, private chat reports, remote delegation and status checks, plus workspace and plan commands. Reports display a static subset of HTML. |
| [0.1.12](https://github.com/microtaro/herdr-pod/compare/v0.1.11...v0.1.12) · Jan 1, 2027 | [1.4.329](https://github.com/stablyai/orca/tree/v1.4.329) · Dec 31, 2026 | Image and file paste, cross-host attachments for direct chats, @ mentions, reply interruption, Git file restoration, multi-folder selection on Windows, additional group answers, Worker placement and follow-ups, and permission changes during a reply. |
| [0.1.11](https://github.com/microtaro/herdr-pod/compare/v0.1.10...v0.1.11) · Jan 1, 2027 | [1.4.329](https://github.com/stablyai/orca/tree/v1.4.329) · Dec 31, 2026 | [Side chats](https://github.com/stablyai/orca/blob/v1.4.329/src/renderer/src/components/native-chat/composer/pickers/use-native-chat-side-chat-command.ts) keep the question in the composer while a different agent is selected for the next turn. Bot creation distinguishes a proposed setup, a manual choice and the host default. Group seats follow Home model and effort changes. Pausing stops active bot turns. Memory cleanup redistributes the shared text budget, and the folded list respects pinned order after alerts. Group mentions ignore code and URLs. Worker reports link back to the original request. |
| [0.1.11](https://github.com/microtaro/herdr-pod/compare/v0.1.10...v0.1.11) · Jan 1, 2027 | [1.4.326](https://github.com/stablyai/orca/tree/v1.4.326) · Dec 29, 2026 | Registered hosts exchange receipts for [direct questions and replies](https://github.com/stablyai/orca/blob/v1.4.326/src/main/runtime/rpc/methods/orchestration/federation/peer-mail-methods.ts). [Project sharing](https://github.com/stablyai/orca/blob/v1.4.326/src/main/runtime/repositories/runtime-project-host-setup-controller.ts) covers environment variable declarations only. Configure values and permissions on each host. |
| [0.1.10](https://github.com/microtaro/herdr-pod/compare/v0.1.9...v0.1.10) · Dec 31, 2026 | Windows app 1.4.327 and [1.4.326 source](https://github.com/stablyai/orca/tree/v1.4.326) (Dec 29) | Hover over a message to copy or reply. In a one-to-one chat, branch from a bot’s answer or rewind to your own message. Model and reasoning choices in the home chat update the bot. Changes in a project chat apply only to that chat. Pod supplies SOUL.md and MEMORY.md when a session starts and sends updates as they change. WSL connection reuse is specific to Pod. |
| [0.1.9](https://github.com/microtaro/herdr-pod/compare/v0.1.8...v0.1.9) · Dec 30, 2026 | [1.4.326](https://github.com/stablyai/orca/releases/tag/v1.4.326) · Dec 29, 2026 | Group repositories in a [project](https://github.com/stablyai/orca/blob/v1.4.326/src/main/bots/workspaces/bot-project-session-context.ts) and check Worker paths and permissions. Updated [session instructions](https://github.com/stablyai/orca/blob/v1.4.326/src/main/bots/turns/bot-preamble.ts), [context updates between turns](https://github.com/stablyai/orca/blob/v1.4.326/src/main/bots/turns/bot-turn-context.ts) and [memory upkeep](https://github.com/stablyai/orca/blob/v1.4.326/src/main/bots/soul-memory/bot-memory-tidy-up.ts). Pod adds per-contact LAN bot sharing, notifications and per-request approval. |
| [0.1.8](https://github.com/microtaro/herdr-pod/compare/v0.1.7...v0.1.8) · Dec 30, 2026 | Pod-specific fix · Orca 1.4.326 remains the reference | When running on Windows, Pod now locates its bundled executable as the mod initializes. Keyboard shortcuts and the database format are unchanged from 0.1.7. |
| [0.1.7](https://github.com/microtaro/herdr-pod/compare/v0.1.6...v0.1.7) · Dec 29, 2026 | [1.4.326](https://github.com/stablyai/orca/releases/tag/v1.4.326) · Dec 29, 2026 | Refined [agent setup](https://github.com/stablyai/orca/blob/v1.4.326/src/renderer/src/components/bots/settings-view/use-bot-agent-setup.ts), [chat font and width](https://github.com/stablyai/orca/blob/v1.4.326/src/shared/native-chat/settings/native-chat-appearance-settings.ts), [snoozing](https://github.com/stablyai/orca/blob/v1.4.326/src/shared/bots/items/bot-item-snooze.ts), Worker questions and approval counts. Drafts remember attachments and one-time recipients. Pod adds optional person-to-person LAN requests with manual review. |
| [0.1.6](https://github.com/microtaro/herdr-pod/compare/v0.1.5...v0.1.6) · Dec 29, 2026 | [1.4.326](https://github.com/stablyai/orca/releases/tag/v1.4.326) · Dec 29, 2026 | [Server setup](https://github.com/stablyai/orca/blob/v1.4.326/src/renderer/src/components/settings/runtime-environments/runtime-add-server-menu.tsx), [remote group members](https://github.com/stablyai/orca/blob/v1.4.326/src/main/bots/groups/bot-group-remote.ts) and [remote Worker records](https://github.com/stablyai/orca/blob/v1.4.326/src/main/runtime/orchestration/federation/remote-owned/remote-owned-reads.ts) over hc. [Changes since 1.4.324](https://github.com/stablyai/orca/compare/v1.4.324...v1.4.326) include defaults for coding and questions, unanswered questions, the scope of shared group history, connector switches and duplicate protection for automation reruns. Mentions can follow Japanese text without a space. Item answers carry their questions, and a local coordinator can send a correction to a Worker without replacing its first answer. |
| [0.1.5](https://github.com/microtaro/herdr-pod/compare/v0.1.4...v0.1.5) · Dec 29, 2026 | [1.4.324](https://github.com/stablyai/orca/releases/tag/v1.4.324) · Dec 27, 2026 | Choose the agent, model, [reasoning effort](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/agent/AgentLaunchEffortColumn.tsx) and [permissions](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/agent/AgentLaunchSetupFooter.tsx) in the [new bot dialog](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/bots/create/NewBotDialog.tsx). Group chats flag [messages with no recipient](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/bots/groups/BotGroupUnaskedLine.tsx) and show settings for a single recipient. Picking a bot or [folder](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/bots/folders/BotFolderIconPopover.tsx) image preserves the name you typed. If a remote host rejects a request, Pod shows its reason. |
| [0.1.4](https://github.com/microtaro/herdr-pod/compare/v0.1.3...v0.1.4) · Dec 28, 2026 | [1.4.324](https://github.com/stablyai/orca/releases/tag/v1.4.324) · Dec 27, 2026 | We followed Orca’s [settings categories](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/settings/navigation/settings-pages.ts), [accounts and computers](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/settings/bots/BotSettingsGroups.tsx), [connectors for each bot](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/settings/bots/BotConnectorsSection.tsx) and [service picker](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/bots/connectors/AddConnectorDialog.tsx). In Pod, [Mods settings](#mods-settings) lets you control visibility and execution separately. GitHub is built in. Other Herdr mods can [register connectors](#bot-connectors). |
| [0.1.3](https://github.com/microtaro/herdr-pod/compare/v0.1.2...v0.1.3) · Dec 28, 2026 | [1.4.324](https://github.com/stablyai/orca/releases/tag/v1.4.324) · Dec 27, 2026 | [Show or hide Automations](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/settings/appearance/AppearanceSidebarAdvancedSettings.tsx#L84-L98). Herdr Pod adds a separate GitHub switch. The optional [Bots Compact layout](#optional-compact-sidebar) lets you set one row height for Spaces, Agents and Bots. Git ahead and behind counts appear next to each project name. |
| [0.1.2](https://github.com/microtaro/herdr-pod/compare/v0.1.1...v0.1.2) · Dec 28, 2026 | [1.4.324](https://github.com/stablyai/orca/releases/tag/v1.4.324) · Dec 27, 2026 | [Pick a bot picture](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/bots/avatars/BotPicturePicker.tsx) while creating or editing a bot. [Load model choices from the execution host](https://github.com/stablyai/orca/blob/v1.4.324/src/main/runtime/agent-session/model-catalog/structured-agent-model-catalog-discovery.ts) even before the first chat. |
| [0.1.1](https://github.com/microtaro/herdr-pod/compare/v0.1.0...v0.1.1) · Dec 28, 2026 | [1.4.324](https://github.com/stablyai/orca/releases/tag/v1.4.324) · Dec 27, 2026 | [Send a GitHub task to a new bot conversation](https://github.com/stablyai/orca/blob/v1.4.324/src/shared/bots/bot-task-handoff.ts), [reopen the last task](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/components/bots/items/bot-item-cold-restore.ts) and [check the original line before editing a dated memory](https://github.com/stablyai/orca/blob/v1.4.324/src/main/runtime/rpc/methods/bots/soul-memory/bots-memory.ts#L104-L115). |
| 0.1.1 · Dec 28, 2026 | [1.4.323](https://github.com/stablyai/orca/releases/tag/v1.4.323) · Dec 26, 2026 through 1.4.324 | [Multi-host lists](https://github.com/stablyai/orca/blob/v1.4.324/src/renderer/src/lib/bot-host-listing.ts), [GitHub accounts and default bots](https://github.com/stablyai/orca/blob/v1.4.324/src/main/runtime/rpc/methods/bots/connectors/bots-github.ts), comment requests, replies and selected events. |
| [0.1.0](https://github.com/microtaro/herdr-pod/tree/v0.1.0) · Dec 28, 2026 | [Dec 25 source](https://github.com/stablyai/orca/tree/60ac12c0b0e40c0b127aac61536b5382fc04daa7) and [1.4.323](https://github.com/stablyai/orca/tree/v1.4.323) · Dec 26, 2026 | Bot homes, memory, group chats, messages between bots, tasks, Workers and automations. Fixes for home changes, closing Workers and recovering approvals after a restart. |

We plan to check new Orca Bots releases regularly and record what we adopt and where the products differ. The reference versions describe the features we studied. Other features may differ or be missing.

## Install

In Herdr Desktop for Windows, go to **Settings → Machines → This computer**, choose the execution host and restart Herdr. Once the main window opens, close Herdr.

| Requirements | Run on Windows | Run in WSL |
| --- | --- | --- |
| This computer | Windows | A WSL distribution such as Ubuntu |
| Build tools | Rust with Cargo and the Visual Studio C++ Build Tools | Rust with Cargo and a C compiler in WSL |
| Commands | Windows versions of `hc` and Git | WSL versions of `hc` and Git |
| AI tools (only for bots) | Sign in on Windows | Sign in inside WSL |

Use stable Rust with support for Edition 2024. You can use tools such as Codex, Claude Code and Antigravity CLI (`agy`). The terms and pricing of each service apply.

### Run on Windows

In Windows PowerShell, make sure `herdr-app.exe`, `hc.exe`, `git.exe` and `cargo.exe` are on PATH.

```powershell
git clone https://github.com/microtaro/herdr-pod.git
cd herdr-pod
.\scripts\bots-mod.ps1
```

Check that the build and `herdr-app check` succeeded and that the destination is correct. Then install the mod.

```powershell
.\scripts\bots-mod.ps1 -Install
```

### Run in WSL

Start in your WSL home directory. Keep the checkout in place after installation. Herdr Pod continues to use the executable and templates there.

```bash
git clone https://github.com/microtaro/herdr-pod.git
cd herdr-pod
bash scripts/bots-mod.sh --check
```

After the build and checks pass, verify the destination and install.

```bash
bash scripts/bots-mod.sh --install
```

Both installers default to `%USERPROFILE%\.config\herdr-app\mods\bots`. They stop if that folder already exists.

### Upgrade to 0.1.16

Finish active work, including anything still running in the background, and back up the [data directory](#data-and-permissions), executable and mod on each host. Update the desktop mod and Pod on all hosts together, keeping config.js and hosts.js. The database stays at v78 when upgrading from 0.1.15.

[Continuing after a usage limit](#after-a-usage-limit) is on by default.

### Upgrade to 0.1.15

Finish active work, including anything still running in the background, and back up the [data directory](#data-and-permissions), executable and mod on each host. Background work does not survive an upgrade or restart. Update the desktop mod and Pod on all hosts together, keeping config.js and hosts.js. The database stays at v78 when upgrading from 0.1.14.

### Upgrade to 0.1.14

Finish active work and back up the [data directory](#data-and-permissions), executable and mod on each host. Update the desktop mod and Pod on all hosts together, keeping config.js and hosts.js. The database stays at v78 when upgrading from 0.1.13. [Full-text search](#search-past-work) is off by default. Enabling it also indexes supported conversations outside Pod.

### Upgrade to 0.1.13

Back up the [data directory](#data-and-permissions), executable and mod on each host. Finish active work, then update the desktop mod and Pod on each execution host together. Keep your existing config.js and hosts.js. The database stays at v78 when upgrading from 0.1.12. The in-chat guides work without a separate skill installation.

### Upgrade to 0.1.12

Back up the [data directory](#data-and-permissions), executable and mod on each host. First launch upgrades the 0.1.11 database from v76 to v78. Update both hosts to transfer attachments and follow up on remote work. To roll back, stop the runtime and restore the matching pre-upgrade backup.

### Upgrade to 0.1.11

On first launch, 0.1.11 updates the 0.1.10 database from v64 to v76. Back up the data directory before updating the mod and executable on each host. Update both Windows and WSL for groups spanning the two hosts. To return to 0.1.10, stop the updated runtime and restore the pre-upgrade data directory together with the earlier executable and mod.

### Upgrade from 0.1.8 or earlier

Finish any work, stop the timer, close Herdr and the Bots terminals, and wait for the background processes to exit. Back up the [data directory](#data-and-permissions) and the old mod. Update both the mod and the Rust executable on each host. The first launch applies all database updates through v76. Keep your pre-upgrade backup for rollback.

If you have a pending Worker proposal from 0.1.8 or earlier, ask the bot to propose it again so you can verify the working directory and permissions.

1. Get the new source in a separate folder. Run the build and checks above.
2. Move `mods\bots` and `layouts\bots.json` out of `%USERPROFILE%\.config\herdr-app` on Windows. If you use Bots Compact, move `mods\pod-side` and `layouts\bots-compact.json` as well. Keeping an old layout leaves the old controls in Look. Keep the old WSL checkout if you used one.
3. Install the new version. Transfer any additional host entries from your old `hosts.js` to the new file. For Windows execution, keep the new `config.js`. Open Herdr, check your bots and conversations and reinstall [Bots Compact](#optional-compact-sidebar) if needed.
4. To roll back, close Herdr, stop background processes and restore the old mods, layouts and pre-upgrade data together.

## Start a group chat

1. Start **Herdr** on Windows and choose **Bots を開く** (Open Bots) in the command palette. To check the host and its AI tools, open **… → その他 → 実行環境を確認** in the Bots sidebar.
2. Use **＋ → 新規ボット** (New bot) to create a designer and a reviewer. Click the picture to choose a character, background color and outfit. Enter a name and role, then choose a host.
3. Open **チャット既定** (Chat defaults) under **Agent**. Pick an agent and model. Supported models show **推論レベル** (Reasoning effort) in the right column or on a slider at the bottom in narrow windows. Choose **権限** (Permissions) at the bottom, then **完了 → 作成** (Done → Create).
4. Choose **＋ → 新規グループチャット**, select both bots and name the group. Open **返信 → すべてのボット** (Reply → All bots) in the composer, or type `@everyone` in your message.

> We’re building a timer. Designer, suggest three essential features. Reviewer, identify one interaction we might overlook.

Start a separate thread with **＋** above the group chat. Click the group name on the right to reopen closed threads. When a message addresses one bot, the composer shows that member’s model and permissions. These controls disappear for multiple recipients.

### Change the model, reasoning effort and permissions

- Click the gear on a bot’s home panel. Open **Agent とモデル** (Agent and model) to choose the model and adjust the effort slider. **権限** (Permissions) is the next row in settings. Changes to the model, permissions, project and switches save immediately. Use **保存** (Save) for text such as the name and role.
- Choosing a model or reasoning effort in Home also changes the bot’s default. A side chat keeps its own model. In a group, the choice applies to one member in that conversation. Chat permissions stay within the bot’s allowed access.
- Use the permission icon during a reply or while messages are queued. The choice applies to that chat or the selected group member. Claude receives supported changes immediately. Codex and switches to read-only take effect next turn. Operations already underway continue.
- Launch settings saved through the gear also apply to open regular conversations on the same agent. Changing the model or effort in Home updates that bot’s seats in existing groups on the same agent. Other individual chats keep their choices.
- Pausing a bot stops its active conversations and its own group turns. Other members and independent workers keep running. Queued posts and worker reports wait for resume. Unread direct questions and handoffs are dropped.
- Choices depend on the CLI and account on the execution host. Click **↻** to refresh the list or enter a model ID manually. You can also pick a model for a new chat or Worker.

To see Bots in the sidebar, switch to the `bots` layout. Use the arrows to swap Bots and the usual Spaces and Agents sections. If the installer could not derive that layout from your default, you can still use the Bots tab.

Send `/plan` by itself in a personal Claude or Codex chat to enter plan mode without adding a message. Send `/plan identify affected files` to start with a request. Plan mode stays on for that conversation. Select **Plan** in the composer to exit. Queued requests keep the mode they had when submitted.

Select a model first for Codex. Plan mode is unavailable in read-only chats and groups. Changing modes leaves the bot’s permissions unchanged.

In an individual chat, send `/side question` or `/btw question` to branch from the last reply. Picking a suggestion completes the command. If you chose another agent, send a regular message first or switch back. Updated hosts keep the draft if another window changes the source before submission.

**Difference from 1.4.329**  Custom ACP agent registration is unavailable.

## Work across repositories in one request

1. Choose the first repository under **Project** in the bot’s settings.
2. On the right, open **Home → project name → Open project settings → Add**. Select a folder on disk or link an existing repository on the same host.
3. Use **＋** next to the project name. Enter a branch name, select this task’s repositories and choose **Create**. The first repository stays selected.
4. Send one request in the new chat.

> Use the same date format across all three repositories. Report the changes and test results together.

Each Git repository gets its own worktree on a branch with the same name. **Plain folders link to the original files.** Changing membership leaves existing worktrees in place. An optional instructions file is relative to the first repository.

With delegation enabled, a Worker can start a helper in a registered workspace or a new Git worktree on the same host. Helpers inherit the task’s repository selection. To include a repository added later, create a new task workspace and select it there.

To delegate, ask for one Worker per repository in the home chat. Check each proposed path and permission before starting it. Request a fresh proposal if the membership or permissions change. **Ask** starts Codex in read-only mode and routes approval requests to you. Full access requires an explicit selection.

### Share project settings

Save the project, open **ホストと作業場所** (Host and working directory), then select a project on a registered Windows or WSL host. Check the destinations before confirming. Pod shares variable names, whether each variable is required and when it is used. Set values, credentials, permissions and working paths separately on each host. If a destination was offline, reconnect and choose **宣言を再送…** (Resend declarations).

## After a usage limit

When your request in a personal chat hits a usage limit, Pod asks the agent to continue once the limit resets. It does not send the same request again. Messages that arrive in the meantime are delivered afterwards.

This works while the Bots tab is open, or while **タブを閉じても実行する** (run with the tab closed) is on under automations. Once 24 hours have passed since the reset, Pod no longer continues the chat by itself.

To call it off for one chat, select **自動で続けるのをやめる** (stop continuing automatically) under the request. To turn it off everywhere, clear **使用上限の解除後に会話を自動で続ける** (continue chats after a usage limit) in **Mods 設定** (mod settings).

## Suggestions and retries

New Codex and Claude bots start checking for work every four hours on weekdays after your first request. You can turn this off in the bot’s settings. For automations that target a project directly, read the response in the run history.

Choose **Start** to put a suggestion in the home chat as an unsent draft. Check the request and workspace before sending it. Open suggestions stay visible for up to three days. Each successful check keeps only suggestions that still apply. Pod suppresses suggestions you started for 14 days and suggestions you dismissed for 30 days.

If an automation failed before it started, **Send again** sends its original request to the same chat once. The attempt counts even if delivery fails. **Rerun** uses the current automation settings.

## Changing how a bot works in chat

In a private chat, ask your bot to do its own coding from now on or to ask questions in chat. When the bot saves the preference, it takes effect on the next message. You can reset either choice to its default. Open tasks, running Workers and permissions stay as they are.

When a task awaiting your answer changes, the bot receives its number and a short question in the originating chat. If you answer there, Pod prompts the bot to check the latest version and record the answer. Check the task history to see what it saved.

## Choose a skill or delegate work

In a private bot chat, type `/` and choose a skill. Codex also accepts `$`. Picking an entry associates its file with the draft. Removing the name clears that selection. Codex receives a structured reference when available. Other agents receive the command in the message. A local Worker running in the bot's home can also see skills from explicitly linked projects.

Run these commands with the same `herdr-bots` executable the bot uses. The guides are bundled with it. For native terminal operations, use `hc --skill`.

```sh
herdr-bots skills list
herdr-bots skills get pod-cli --reference bots
herdr-bots skills get orchestration --reference placement-and-remote
herdr-bots bot work list --bot "My bot" --json
```

For a Worker on another registered host, look up `server.on` and the bot ID in the same row of `herdr-bots bot list --json`. A bot must have delegation enabled and obtain your approval before dispatch. Check the dispatch ID before retrying. A remote `new-child` creates an independent workspace.

### Find and update guides

`herdr-bots skills installed --json` lists the skills discovered in your current directory and user profile. A bot's own skills stay separate from linked project skills. Pod repairs managed links on startup and checks unavailable WSL projects again on later turns.

To let agents discover the bundled guides outside a Pod chat, preview the changes from your own terminal. Remove `--dry-run` to apply. Add `--local` to target the current directory. Updates skip missing guides and preserve edits. An explicit `--force` backs up a replaced folder. A local runtime can refresh recognized older copies in your user profile after you have installed the guides there.

```sh
herdr-bots skills install --skill pod-cli --agent codex,claude --dry-run
herdr-bots skills update --all --dry-run
herdr-bots repo list --json
herdr-bots worktree ps --since 7d --limit 20 --json
herdr-bots orchestration worker-list --include-remote --json
```

Use `skills get pod-cli --reference worktrees` for workspace selection and `skills get orchestration --reference coordinator-loop` for plans, tasks and decisions. The owner can use `worker-list --on HOST` to list a registered host's own workers. `--include-remote` checks the remote assignments on the current page and reports connection errors alongside the saved entries.

### Open a report in a private chat

Ask the bot for a table or report in the chat. Select the title under its reply to expand or collapse the preview. Pod can display static HTML text and tables up to 512 KiB from that conversation's folder on the execution host. Scripts, styles, images and external resources are excluded.

### Search past work

Choose a host in **Mods 設定 → 過去の作業**. Initially, you can search Pod chat names only. Enabling full-text search stores the user's and agent's messages in an index on that host. It covers supported Codex, Claude and Antigravity histories for the same OS user, including conversations outside Pod. Tool output is excluded.

Filter by host, project, workspace or agent and sort by relevance or recency. **有効な全ホスト** combines results from hosts with indexing enabled. A bot can search its host's index on a direct request from its owner in a private chat. Disabling search keeps the index. To remove the indexed text, disable search and choose **索引を消去**. Original histories are preserved.

```sh
herdr-bots search --index-status --json
herdr-bots search --query "previous investigation" --agent codex --sort newest --limit 10 --json
herdr-bots skills get orchestration --references
```

### Inspect workspaces

Use **Mods 設定 → 作業場所** to find a workspace by host and select a chat. Switching requires a Bots window connected to that host. The cleanup preview explains why a worktree is protected. Only the owner can confirm removal of an individual eligible checkout. The Git branch and chat history remain.

After finding recent activity with `herdr-bots worktree ps --since 7d --json`, list the target host without a time filter to get an actionable ID. See `herdr-bots skills get pod-cli --reference worktrees` for creation and switching.

## Worker reports

A Worker sends one `worker_done` report through the turn's `act` command. The final chat reply stays in the conversation. If the turn ends without a report or a pending request, Pod waits 1.5 seconds for another instruction, then alerts the coordinator and leaves the assignment open. Check the same Worker before resending a task when delivery is uncertain.

For local automation scripts that start and stop the coordinator, use `orchestration.coordinatorStart` and `orchestration.coordinatorStop`. The retired Orca calls `orchestration.run` and `orchestration.runStop` now return an error. The plan controls use the new names.

For paged results from `orchestration.runList`, pass `nextCursor` as the next `cursor`. Exclude `run_legacy_local` and `run_unbound` when selecting plans to run. They hold historical state and mail outside a plan. If a Worker launch is uncertain, check its request ID with `orchestration.requestShow`. Use the original arguments and `retryRequest` to recover the receipt. A missing receipt leaves the outcome unknown.

## Mods settings

Click **Mods 設定** in the sidebar. **Ctrl+Shift+P → Mods 設定** opens the same dialog even if you have hidden the sidebar or have no project open.

| Page | Controls |
|---|---|
| 表示 (Appearance) | Set compact mode and row height. Bots Compact also offers Git colors. |
| [サーバー (Servers)](#register-a-server) | Choose a host already registered in hc or add a new one. Install Pod on the host, disable the connection or remove it from Pod. |
| [LAN の依頼 (LAN requests)](#lan-requests) | Address a person or a bot they share with you. Off by default. |
| Bots | Show or hide the list, create and edit bots, or stop new requests on a host. Work already underway continues. |
| オートメーション (Automations) | Show or hide the button, manage schedules, or pause scheduled and event runs, automatic GitHub requests and automatic replies. |
| 連携 (Integrations) | Show or hide GitHub, check sign-in and set the default bot. Disabling GitHub keeps saved connections and the host’s `gh` sign-in. |

**To change visibility**, use **サイドバーに表示**. The choice applies across hosts on this desktop. In the `bots` and **Bots Compact** layouts, Herdr’s **Settings → Look → Show Mods** hides the whole Pod section. Hiding controls leaves schedules and connections active.

**To stop a feature**, turn off **有効にする** on the chosen host. This affects all clients of that host. With Bots off and GitHub on, you can still browse issues and pull requests under **連携 → Issue・PR を開く**. Assigning work and automatically checking for requests in comments require Bots.

## LAN requests

Both people need Pod 0.1.7 or later. Open Pod on your own primary execution host. You can send a request, read it and reply by hand with **zero bots and no AI sign-in** on either side. You do not need to register the other computer in hc. A contact cannot operate your PC or start your bots. LAN requests are off by default.

1. Open **Mods 設定 → LAN の依頼 → 接続を設定**. One person selects **LAN で待受** (listen on LAN) and enters the host's private IPv4 address and port, e.g. `192.168.1.10:45971`. You can enter the IP and click **空きポートを選ぶ** to pick an available port. For two environments on one PC, use **この PC 内で待受**.
2. The other person selects **相手に接続** (connect). Both click **保存して有効化**. Check that the listener shows **待受中**. Exchange public codes using **自分のコードをコピー**. Each person chooses **＋ 相手を追加 → 接続先を確認** and verifies the name, public key and endpoint with the other person over a trusted channel before confirming.
3. In the sidebar open **LAN の依頼**, choose a contact, then **＋ 新しい依頼**. Select **本人** (the person) or one of the bots they shared. Check the recipient and text before clicking **この内容で送信**. The limit is 8192 UTF-8 bytes.
4. While Pod is open, click the Herdr notification showing the sender and recipient to see the request. Unread requests remain under **LAN の依頼** in the sidebar.
5. For personal requests, click **返信を書く** to reply by hand. To ask your own bot for advice, use **ボットに相談** and write a separate instruction. Only the instruction you type enters that chat.
6. For a request addressed to a bot, open **依頼を確認**, read the text and choose **今回だけ許可** (allow once) or **見送る** (decline). Approval starts a fresh read-only chat with that bot and the exact request. The sender receives your decision.
7. Answers stay private until you send a reply. Use **回答を下書きに使う** to edit a draft and review it before sending.

**To receive requests for a bot**, both people need Pod 0.1.9 or later. Open a contact and choose **ボットの共有**. All bots start private. Only this contact receives the selected names and contact-specific addresses on the next connection. **共有を解除** revokes access and cancels requests awaiting your approval. Previously approved work continues. LAN contacts cannot join groups.

The execution hosts need a route to the chosen TCP port. Pod uses the [Noise](https://noiseprotocol.org/noise.html) KK pattern with pinned public keys. Each host keeps its own contacts and history. Keep the private `.lan-key` file in your data directory to yourself. If the listener changes networks, the contact can update its code using **編集**.

Queued messages are retried on reconnect. Use **この相手との接続を解除** to revoke one contact or **LAN をオフにする** to disable the feature. These actions remove the affected shares and cancel pending messages. Already delivered text cannot be recalled. Use **サーバー** for groups spanning your own hosts.

We verified manual delivery and replies with no bots on either side in two isolated Windows environments on one PC. We also tested requests in both directions between Windows and WSL, including private consultations with Claude and Codex. We tested bot notifications, approval, decline, replies and revocation with a simulated agent in two environments on one Windows PC. We have not tested two separate PCs on a corporate LAN.

## Optional compact sidebar

**Bots Compact** requires Herdr Pod 0.1.3 or later to resize the Bots list. It keeps the existing `bots` layout available and adds a second layout. Green **↑** after a project name counts local commits missing from its upstream. Red **↓** counts upstream commits missing locally. These numbers use the last known Git refs. Uncommitted files do not count.

With Herdr open and the `bots` layout installed, run the check from the repository root. Add `-Install` to the same command to install and switch layouts.

| Shell | Check |
|---|---|
| Windows PowerShell | `./scripts/pod-side.ps1` |
| WSL | `powershell.exe -NoProfile -File "$(wslpath -w "$PWD/scripts/pod-side.ps1")"` |

Under **Mods 設定 → 表示 → コンパクトモード**, choose a row height for Spaces, Agents and Bots (21, 23, 26 or 30 px before zoom, default 23). This also sizes the GitHub and automation buttons. Drag the dividers to size each section independently. **Git の差分を色分け** toggles the colors. Choose `bots` to return to the original layout.

The installer uses a local copy of Herdr's `sheet-side` files. We tested Herdr Desktop 0.1.21. This copy does not update automatically with Herdr. The installer leaves existing `pod-side` and `bots-compact` installations untouched.

## Add more hosts

For example, keep Windows as your primary host and list Ubuntu bots in the same sidebar. Set up hc and sign in to the agent CLIs on each host. Install the UI mod on the desktop. Pod can install the matching runtime over hc.

### Register a server

[Orca 1.4.326](https://github.com/stablyai/orca/blob/v1.4.326/src/renderer/src/components/bots/groups/bot-group-members-dialog-roster.ts#L16-L51) mixes bots from paired runtimes. It excludes plain SSH hosts and WSL reached through a paired PC. Pod checks the identity of each remote workspace over a direct hc connection. An SSH or `--via` route becomes eligible for mixed groups after you register the remote Pod in **Mods 設定**. The group lives on the primary host. Each bot keeps its own home, files and login on its host.

1. Open **Mods 設定 → サーバー → ＋ サーバーを追加**. Choose an existing hc machine, SSH, or the other side of a Windows and WSL installation. Available choices depend on your primary host.
2. For a new connection, enter a unique hc alias. For SSH, use a trusted destination such as `user@host` with keys and host verification already set up. From Windows, enter the WSL distribution name. From WSL, enter the path to Windows hc, such as `/mnt/c/…/hc.exe`. These last two options use hc's `--via`. Leave the session field empty unless the other side uses a named hc session.
3. If the other host needs Pod, select **接続先に Pod を導入…**. A new connection offers **hc に登録して Pod の導入方法を確認…**. Check the host, platform, transfer size and build method, then choose **導入して接続**. Going back keeps the hc registration. If the same Pod version is already installed, enter the executable path as the destination sees it, such as `/home/me/herdr-pod/target/release/herdr-bots` or `C:\dev\herdr-pod\target\release\herdr-bots.exe`. Choose **接続**. Use only trusted hosts. If hc connects but cannot find Pod, choose **登録済みの hc** to correct the path.
4. On the primary host choose **＋ → 新規グループチャット**. A mixed group needs at least one bot from the primary host. If all selected bots are on one remote host, that host owns the group. Rename bots first if their names conflict.
5. Type `@name` or `@everyone`. Each remote bot receives the post and quoted conversation context in its home chat. Image files stay on the sending host. Secrets and paths typed into the message can reach the other host. If delivery is uncertain, Pod checks for a receipt. Stopping a room cannot cancel work already running on another server. Replies appear where they arrived in the conversation. If someone posted in between, select the quote above the answer to return to the question.

In a task, choose **＋ Worker を起動 → 別のサーバーで実行**. The Worker uses the other host's workspace and sends questions, progress and reports back. Open the execution host for terminal output and permissions. **Worker を停止** requests a stop on that host. Pending stop requests resume after reconnection.

Pod installs into a versioned folder under `~/.herdr-pod` on Linux or `%USERPROFILE%\.herdr-pod` on Windows. It verifies the transfer, binary and assets before reusing a version. For a different OS or CPU, put the matching trusted executable under `targets/<os>-<arch>/` in the primary host’s Pod data directory, for example `targets/windows-x86_64/herdr-bots.exe`. Without a matching binary, Pod sends the listed source files and builds on the destination. This needs Cargo, a native build toolchain and access to the locked dependencies. The installer sends no bot data or credentials.

Pod follows hc renames and keeps a custom display name. Removing a machine in hc removes its registration in Pod when the list refreshes. Its history stays available. A temporary registration stays hidden. An offline machine stays on the list.

**無効にする** disables a server in Pod. **外す** removes it from Pod's list. The hc machine, remote bots and records remain. Use the group editor to remove a member.

### Existing hosts.js configuration

Select **グループで使う** in the server list to register a `machine` entry for group use. A direct `wsl` entry supports browsing and switching hosts. Remove that line when migrating to a registered route to avoid duplicates.

Close Herdr and edit `%USERPROFILE%\.config\herdr-app\mods\bots\hosts.js` on Windows. List **additional hosts only**. This example uses Ubuntu directly and a second machine registered as `build` in `hc machine ls`. Remove any unused entry and adjust the names and paths.

```js
export const hosts = [
  { name: "Ubuntu", wsl: "Ubuntu", cli: "/home/me/herdr-pod/target/release/herdr-bots" },
  { name: "Build", machine: "build", cli: "/home/me/herdr-pod/target/release/herdr-bots" },
];
```

- Set `name` to the display label. Use either `wsl` for a distribution or `machine` for an hc machine known to the primary host. Set `cli` to the absolute path on the target. Only use trusted machines and executables. Avoid listing the same data directory twice.
- Start Herdr and select a bot or group from the sidebar. Select a host before creating a bot. The last list of names stays visible while a host is offline. Conversations and drafts are separate for each host.
- Open the execution host to change a remote bot’s model or permissions.

## Bot connectors

1. Under **Mods 設定 → Bots**, find the host, click the bot name and choose **コネクター（連携）** (Connectors). If you have no bots, choose **＋ 新規ボット** first. You can also open the **コネクター** tab at the top right of a conversation.
2. Click **＋ コネクターを追加** (or **＋** for an additional connection), search for a service and confirm the connection. GitHub is built in. Trusted Herdr mods can register additional services.
3. Each connection has **設定** (Settings) and **外す** (Remove). You can also disable or re-enable GitHub for an individual bot while retaining the connection. Removing a connection affects only this bot on the selected host. GitHub removal clears the local inbox for that repository and bot. Conversations, posts and account sign-in remain intact. Hiding a sidebar button leaves connections active.

The [standalone example](tests/desktop/pod-example/main.js) demonstrates registration and setup without contacting an external service. It is excluded from the normal install. A connector mod registers display information under `herdr-pod.connectors.v1` and handles setup in its own dialog. Shared values are visible to other mods. Keep credentials in the provider. The host stores a connection ID, destination ID and label for each bot. A provider can send events to that connection with `bots.connectors.emit`. For example, a bot can run an automation on `pod-example.ready`.

## GitHub

This integration is optional. On the execution host, check your [GitHub CLI](https://cli.github.com/) sign-in with `gh auth status --hostname github.com`.

**Send a task to a bot.** Under **GitHub → 仕事**, enter `owner/repo` or `owner/projects/number`, click **一覧を取得** and choose a row. GitHub Projects requires read access (`read:project`). You can also paste a GitHub issue or pull request URL directly. Choose a bot, add an optional note and click **ボットに送る**. The new conversation starts with just the link and note. This action does not post to GitHub.

**Connect a repository.** Open **連携 → ＋ 追加 → GitHub** on the bot and set its repository and handle. Under **Mods 設定 → 連携**, choose a default from the connected bots on each host. **接続を解除** removes all connections and inbox entries for that account on the selected host. Other hosts and your `gh` sign-in are unaffected.

**Receive requests in comments.** Herdr Pod checks new issue, pull request and inline review comments after you connect. Start a comment with `@herdr-pod mina Please review the tests` or use `@herdr-pod: Please review the tests` for the default bot. GitHub mentions can notify other accounts.

- By default only your own requests are accepted. To add a requester, look up the user and check their numeric ID. You must review requests from other people before running them.
- Open **受信箱** (Inbox) to review a request. Edit the answer and check the destination and text before posting. Replies appear under the account signed in to gh. For your own new requests you can opt into automatic execution or automatic execution and posting. Check the repository and permissions before enabling automatic posting.
- Checks run about once a minute while the Bots tab is open. Use **今すぐ受信** to check immediately. Under automations, **タブを閉じても実行する** enables the hc timer to keep checking with the tab closed. Disconnecting leaves existing chats and posted comments in place.
- Supported automation events are `github.comment`, `github.review_comment`, `github.mentioned`, `github.issue_opened`, `github.issue_closed`, `github.pr_opened`, `github.pr_closed`, `github.pr_merged`, `github.workflow_finished`, `github.ci_passed`, `github.ci_failed` and `github.ci_finished`. Each bot listens on its connected repositories. Comment and issue or PR events cover items authored by the connected user. Actions checks cover the latest 100 completed runs from the same repository. CI events refer to individual PR workflows. Polling can miss rapid changes.

### What we tested with hosts and GitHub

| Feature | Coverage |
| --- | --- |
| Hosts | Windows and WSL bots appeared in the same Windows Herdr window. Drafts stayed separate when switching. We tested hc machine reads, writes and reconnection between sessions on one PC. We tested installation and group messages in both directions between Windows and WSL over SSH and `--via` on one PC. SSH used a temporary test server. A group with Codex, Claude Code and agy answered individual mentions. A second physical PC remains untested. |
| GitHub | We verified sign-in, user lookup, PR lists, connection settings and disconnection against GitHub. During 0.1.5 testing, Pod posted one approved reply to a private issue. We verified the text and comment count on GitHub. In 0.1.6, Codex answered a simulated mention from the account owner. The offline GitHub test recorded one automatic reply, no duplicate on resync and a pending request from a different member. Projects and event tests also used sample data. |

## Data and permissions

Herdr Pod stores conversations, memories, attachments, tasks, LAN contacts and messages as plaintext on the execution host. The default is `%USERPROFILE%\.herdr-bots` on Windows or `~/.herdr-bots` in WSL. Set `HERDR_BOTS_HOME` to change it. The Windows mod folder also stores profile images. The desktop saves chat and task comment drafts locally. Drafts store attachment paths, so keep the original files in place until you send them. In multi-host mode the desktop caches the names of bots and groups for offline display. Each host’s database holds GitHub connections, requesters, received requests and replies. The gh CLI handles authentication.

A bot’s direct `status` report is recorded on its open task. If several tasks are open, specify the task. Use a question or handoff when another bot needs to act. Group messages and Worker instructions keep their delivery routes.

Pod returns a request ID for direct status reports and for creating or selecting runs, creating or updating tasks, and creating or resolving decision gates. Use `retryRequest` with that ID and the original input to recover an earlier result. If no receipt remains, Pod refuses the retry. When Pod issues a new ID, it removes completed automatic receipts older than 30 days and makes room for new ones at 10,000 records. This leaves pending requests and caller-supplied IDs intact.

AI tools receive roles, memories, relevant messages, attachments and task details. Bots and Workers share the execution host user’s permissions. Choose trusted repositories and check the permissions of each CLI.

## Credits and license

<p>
  <img src="mods/bots/faces/A1.webp" width="60" alt="Orca bot A1">
  <img src="mods/bots/faces/B1.webp" width="60" alt="Orca bot B1">
  <img src="mods/bots/faces/H1.webp" width="60" alt="Orca bot H1">
</p>

We use [Orca’s mascots and outfits](https://github.com/stablyai/orca/tree/60ac12c0b0e40c0b127aac61536b5382fc04daa7/src/shared/bot-mascots). We adapted [outfit placement](mods/bots/outfits.js), [bot templates](mods/bots/catalog.js) and [bundled skills](bots/templates) for Herdr. The three faces above are available in the mod.

- Orca contributions © 2026 Lovecast Inc. — [Orca MIT license](mods/bots/ORCA-LICENSE) · [Bundled templates license](bots/templates/LICENSE)
- Original Herdr Pod work © 2026 microtaro — [MIT license](LICENSE)

Thank you to the [Herdr](https://github.com/herdrdev/herdr-app) team for the desktop mod system and terminal management. Herdr Pod is independent of Orca and Herdr.
