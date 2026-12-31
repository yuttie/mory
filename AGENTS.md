# Instructions for Agents

## Project overview

`mory` is a personal, single-user notes app: a Rust/axum backend (`backend/`, crate `moried`) serving notes as files in a Git repository, and a Vue 3 / Vuetify frontend (`frontend/`).

Layout of the tracked sources:

- `backend/src/main.rs` — the server: routes, handlers, the `v2` module, and `models`.
- `backend/src/ical.rs` — parsing subscribed iCal feeds and expanding their recurrences.
- `backend/src/note_events.rs` — expanding the events a note declares, the Rust twin of `eventsFromEntries`, for event alarms and the occurrences `list_agenda` and `list_events` return.
- `backend/src/note_moves.rs` — where a note goes in the note tree: the renames that put it under another note, in a folder or at the top level, and those that give a file another name where it stands, for the web app's Move and Rename and the `move_note` and `rename_note` tools alike.
- `backend/src/note_text.rs` — a note's title and the text under it, changed in place and checked by parsing the result again, as the task editor reads a task: what `update_task` writes for a `title` or a `body`.
- `backend/src/uploads.rs` — a file sent through MCP: the base64 `upload_file` decodes, and the broken or misplaced file it refuses before the web app's upload commit takes it.
- `backend/src/task_changes.rs` — a task changed or made as the web app asks for it, put into what the task tools take: the bodies of `POST /v2/task-changes` and `POST /v2/tasks`.
- `backend/src/task_moves.rs` — where a task goes in the task tree, as `note_moves.rs` says it of a note, and whether one can be deleted, for the web app's task views and the `move_task` and `delete_task` tools alike.
- `backend/src/agenda.rs` — what is on over some days: the occurrences the notes declare, the imported events no note claims, and the task dates, in one zone, for `list_agenda`.
- `backend/src/alarms.rs` — when each alarm rings: the `alarms:` grammar, the defaults `.mory/calendars.yaml` sets, and a task's dates.
- `backend/src/creation.rs` — a note's `created_at`: the time moried gives a note as it makes one, and keeps through every save after.
- `backend/src/calendar_config.rs` — what `.mory/calendars.yaml` holds that moried or the web app does not read, for refusing an MCP write of it: the Rust twin of the reporting in `frontend/src/calendar-configuration.ts`.
- `backend/src/tasks.rs` — which notes are in the task tree, how they nest, and a task's status: the checks the MCP tools and the alarm scheduler share.
- `backend/src/estimate.rs` — how long a task takes, as `task.estimate` writes it: the Rust twin of `estimateMinutes` in `frontend/src/estimate.ts`, for the task tools.
- `backend/src/urgency.rs` — a task's derived urgency, its lead time, and the defaults `.mory/tasks.yaml` sets: the Rust twin of `frontend/src/urgency.ts`, for `list_tasks`.
- `backend/src/plans.rs` — the day plans in `.mory/plans/`: reading a month as `frontend/src/plans.ts` reads one, writing one, and each change the web app or a plan tool asks for (`plans::Change`, `plans::apply`).
- `backend/src/gc.rs` — packing the repository as it grows: `git gc`, once a day, where it is needed.
- `backend/src/git.rs` — the git commands moried runs, on its own repository whatever repository the environment names.
- `backend/src/csv.rs` — a CSV file read so that a change rewrites only the cells it names.
- `backend/src/tables.rs` — the tables: a `table:` block read as a schema, the rows of its CSV files held to it, each change of rows, and what a rename does to the tables that name what it moved, for the web app and the table tools alike.
- `backend/src/tables/` — the rows over the files they are in, and when another file is begun (`rows.rs`), and what a table comes to beyond its cells: the language of a formula (`formula.rs`), working one out over the tables its relations reach (`calculation.rs`), the views and actions a schema names (`arrangement.rs`), and the rows the search finds by the columns it names (`searched.rs`).
- `backend/src/note_time.rs` — the local wall clock carrying its offset, as a note spells a timestamp.
- `backend/src/schedule.rs` — which alarms ring in a span of time, from the listing and the calendar configuration.
- `backend/src/push.rs` — event alarms sent as Web Push: the VAPID key, the subscription endpoints, and the loop that asks the schedule once a minute and sends what is due.
- `backend/src/oauth.rs` — the OAuth 2.1 authorization server the MCP endpoint needs.
- `backend/src/search/` — searching the notes: `run_search` and grep mode in `mod.rs`, the query language (`query.rs`), the passages a note is cut into (`passage.rs`) and the descriptions of its images but for icons (`image.rs`), which the local text index (`lexical.rs`) is built from as semantic search is, together with the rows of the tables that are searched, and for semantic search alone the embedding provider (`provider.rs`).
- `backend/src/mcp/` — the MCP server: `mod.rs` holds the tool router, `frontmatter.rs` the
  in-place frontmatter editor, and the rest the tools grouped by area.
- `fixtures/calendar/` — iCal feeds and notes both components expand, and the goldens the differential tests compare them against.
- `fixtures/urgency/` — tasks, task settings and task trees, with the urgency and progress both components must derive from them, and the estimates both must read alike.
- `fixtures/plans/` — month plans both components must accept or refuse, and months as moried writes them, which the web app must read.
- `fixtures/frontmatter/` — texts whose fences or keys some reader does not take, with what moried says of each and the editor's marks must say alike, and the letters no frontmatter is read with.
- `fixtures/tables/` — `table:` blocks moried takes whole and those it leaves something of, which the web app's schema must take and refuse alike, in `views.json` what views show of some rows, and in `files.json` which table each CSV file is of, by moried and the web app alike.
- `fixtures/calendar/configurations.yaml` — `.mory/calendars.yaml` written by hand, with each value either component leaves out.
- `backend/src/tests.rs` — in-crate tests, with Git repository fixtures.
- `docs/decisions/` — why a choice was made between several, one record a file; see Decision records.
- `frontend/src/` — `views/` (routed screens), `components/`, `stores/` (Pinia), `api.ts` (backend client), `idb.ts` (IndexedDB cache), `*.spec.ts` (tests next to their subject).

Untracked configuration, build artifacts, and scratch files may exist in the working directory. Do not inspect, modify, or commit them unless the task specifically requires it.

## Philosophy

Three constraints decide most design questions here; `README.md` has the full rationale.

- **The notes must outlive the app.** Every note stays readable and editable with a plain text editor and Git alone. A feature that works only through the web app is the wrong shape.
- **Single-user by design.** No multi-user, sharing, or collaboration features; adding any is out of scope.
- **The repository is the only source of truth.** No database holds primary data. A database may hold only disposable data, such as a cache.

When these instructions do not settle a choice, prefer the option that keeps the notes usable on their own.

## Build and test

Run commands in the component's own directory (`backend/` or `frontend/`) of your worktree, as Working in parallel says.

- Frontend: `pnpm run dev`, `pnpm run build`, `pnpm run test` (vitest), `pnpm run lint`. Type-check with `pnpm exec vue-tsc --noEmit`.
- Backend: `cargo build`, `cargo test`, `cargo clippy`. `bacon` is configured for watch runs.
- Backend tests live in-module (`#[cfg(test)] mod tests`), not in `tests/` — the crate is a binary, so an integration test could not import it.
- Neither `pnpm run lint` nor `vue-tsc` is clean today. Compare the counts before and after your change instead of expecting zero.

## Working in parallel

Several agents and the user work on this repository at once. The main checkout, the directory holding `.claude/worktrees/`, is the user's: they switch it between branches to review them, and their own dev servers run from it. An agent editing or building there races the user's `git switch`, so never do either unless the user asks you to.

### Work in a worktree

Before the first edit, create a worktree on a new branch from `main`, say which branch and worktree you created, and do all of the work in it. If you were started in a worktree already, use that one.

```sh
git worktree add -b <type>/<topic> .claude/worktrees/<topic> main
```

Give the worktree its own `frontend/node_modules` and `backend/target`, never a symlink to the main checkout's or a shared `CARGO_TARGET_DIR`. A symlinked `node_modules` shares Vite's dependency cache with the user's server and lets `pnpm install` change the main checkout, and a shared target makes cargo run a binary built from another worktree's sources, because every worktree writes the same `moried-<hash>`. Pass `--package-import-method=clone` to each install there for the same reason: on Linux pnpm otherwise hard links each file to its copy in the one store every checkout installs from, so a file written in place under one worktree's `node_modules` would change in all of them, the user's included. Where the file system has reflinks, a clone is one, so from a warm store the install takes under a second, and a reflink copy of the main checkout's build makes the first `cargo build` take seconds:

```sh
main=$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")
(cd frontend && pnpm install --frozen-lockfile --package-import-method=clone)
mkdir -p backend/target && cp -a --reflink=auto "$main/backend/target/debug" backend/target/
```

While the worktree holds its branch, nothing else can check the branch out: the user reviews it in the worktree or on its test server and merges it from `main`. If they want it in the main checkout, free it with `git switch --detach` in the worktree. When they say the branch is merged or dropped, stop its test server and `git worktree remove` it; its target alone grows to tens of GB. Leave worktrees you did not create alone.

### Leave a test server running

When you finish a change to `frontend/` or `backend/`, start a test server from the worktree before you report, and leave it running, so the user can try the branch and give feedback while their own servers keep running. It is a pair: the worktree's moried, on a throwaway clone of the notes repository that `NOTES` names, made up for the change where none is given, and a Vite dev server pointed at it. The user's moried allows one origin, so it cannot serve a second frontend.

- Pick an `NN` with both ports free (`ss -ltn`): `31NN` for moried and `81NN` for Vite.
- Everything the server writes goes in the worktree's `.test-server/`, which git ignores and `git worktree remove` takes with it.
- moried runs there with `.env` linked to the main checkout's `backend/.env`, so the user logs in with their usual dev credentials. What must differ is set on the command line; values already in the environment win over `.env`.
- Semantic search stays off: on a fresh cache, moried would embed every note again through OpenAI. Turn it on only for a change to semantic search, and ask the user first.

```sh
mkdir -p .test-server
git clone -q --bare "$NOTES" .test-server/notes
ln -s "$main/backend/.env" .test-server/.env
(cd backend && cargo build)
(cd .test-server && MORIED_LISTEN=127.0.0.1:31NN MORIED_ORIGIN_ALLOWED=http://localhost:81NN \
    MORIED_GIT_DIR=notes MORIED_IMAGE_CACHE_DIR=cache MORIED_SEARCH_INDEX_DIR=search-index \
    MORIED_SEMANTIC_SEARCH_ENABLED=false RUST_LOG=moried=debug \
    setsid nohup ../backend/target/debug/moried > moried.log 2>&1 < /dev/null &)
(cd frontend && VITE_APP_API_URL=http://localhost:31NN/api/ VITE_APP_APPLICATION_ROOT=/ \
    setsid nohup node_modules/.bin/vite --port 81NN --strictPort > ../.test-server/vite.log 2>&1 < /dev/null &)
```

`setsid` lets the servers outlive your session. moried binds its port only after its first cache sync, which takes about a minute where the history is long. Check that both ports answer, then report `http://localhost:81NN/` with the branch and what to try; the user logs in once on the new origin.

Note the PIDs `ss -ltnp` shows for the two ports, and stop the servers by those numbers: `$!` names a wrapper, and a `pkill -f` pattern matches the command running it. Keep the same pair through the user's feedback: Vite picks up frontend edits, and after a backend change you rebuild and restart moried on the same port and clone. Stop the servers you started once the user is done with them, since several Vite servers at once can fail with `EMFILE`, and never stop one you did not start.

## Coding standards

### Code style guidelines

- Use a four-space indent, never tabs.
- Leave no trailing whitespace at the end of a line. Keep it only where it carries meaning, such as the two spaces that force a line break in Markdown.
- Always brace control-flow bodies, even single statements: never `if (x) y();`.
- Terminate every frontend statement with a semicolon; never rely on automatic insertion.
- Add a trailing comma wherever the syntax allows one, so the next entry is a one-line diff.
- Comment *why*, not *what* — the tracked sources explain decisions and constraints, not syntax.

### Text and test data

- Write code, comments, tests, documents, commit messages, and pull-request descriptions for a reader who has seen neither the conversation nor attempts that were never committed.
- If you investigate or verify with real data that is not public, such as production data or personal files, record nothing about that data: not its contents, structure, names, counts, or sizes, even altered.
    - Reproduce what you found with data made up from scratch, and record that instead.
    - If you committed any of it, rewrite that commit, since removing it in a later one leaves it in the history. Ask first if the commit is already on a remote.
- Base reasons on how the software behaves and is likely to be used, not on a particular person's habits, experience, or requests. Never invent a reason.
    - Good: "Nothing shows that the box must be checked, so an entry may be saved without it."
    - Bad: "The user often forgets to check the box."

### Commits

- Commit as the work proceeds, without waiting to be asked.
- Small and focused; never one large commit at the end.
- Split a commit that needs "and" to describe it; combine one too small to stand alone.
- Every commit must build and stand on its own.
    - Verify before committing.
    - A reviewer should be able to read any single commit and understand it without the ones after it.
- Never commit directly to the default branch unless the user explicitly asks for it.
    - Create a branch first, and say which branch you created.
- Follow [Conventional Commits](https://www.conventionalcommits.org/): `type(scope): subject`, where `(scope)` is optional.
    - Type
        - Choose a type best describing your changes from:
            - `fix`
            - `feat` (only for user-facing changes, in either the frontend or the backend)
            - `build`
            - `chore`
            - `ci`
            - `docs`
            - `style` (source formatting only, such as indentation; not visual or CSS changes, which are `feat` when user-facing and `refactor` otherwise)
            - `refactor`
            - `perf`
            - `test`
        - The type decides how git-cliff groups the commit in `CHANGELOG.md`.
        - Put `!` immediately before the colon for a breaking change.
    - Scope
        - Derive `scope` from the path of what you touched, dropping the `src` component and the file extension.
        - Use the most specific scope that is still accurate.
    - Examples:
        - `refactor(backend): ...`
        - `fix(backend/ical): ...`
        - `feat(frontend/views/Home): ...`
        - `feat(frontend/api): ...`
- In the subject and body, record the numbers you measured when they matter to the change, with the conditions and what they mean in practice, such as "opening a list of 10,000 generated entries took 10 s, too slow for everyday use; it now takes 0.1 s".
- Write every commit message, including that of a merge commit, so that it can be understood on its own.
    - Where a change needs explaining, state the problem and then how the change solves it, without assuming that the reader knows the README, design records, or this file.
    - Do not describe a change from a state that the history does not contain, such as "no longer needs a patch" when no commit ever contained the patch.
- Wrap the commit body at approximately 72 columns.
- The rules in this file win over past commit messages; consult those only where these rules leave a case ambiguous.
- Append an `Assisted-by:` trailer naming yourself — the agent, and the model behind it when that is what identifies you.
    - Never guess a model name: if you do not know yours, leave it out and name the agent alone.
    - One line per agent that worked on the commit, in the trailer block at the end of the message.
    - If you are a Claude agent and are separately given a trailer string that does not include the model name, complete it by appending your model name.
    - Examples:
        - `Assisted-by: Claude Opus 5`
        - `Assisted-by: Codex GPT-5.6 Sol`
        - `Assisted-by: GitHub Copilot`
- Do not add session links to commit messages, even if your harness asks for them.

### Merges

- When merging a topic branch that an agent created into the default branch, such as `main` or `master`:
    - Merge only when the user asks; finishing the work is not a request to merge.
    - Rebase the branch onto the local default branch, not its remote-tracking branch, immediately before merging.
        - If the rebase would rewrite commits that are already on a remote, ask before rebasing.
        - After rebasing, run the project's checks, and merge only if they pass.
            - You may skip them if the rebased tip has the same tree as a commit on which they already passed.
    - Never fast-forward; always create a merge commit (`git merge --no-ff`).
    - Keep Git's default subject line, such as `Merge branch 'topic'`, without a Conventional Commits type.
        - Create the merge with `git merge --no-ff --no-edit`, then add the body with `git commit --amend`, leaving the subject unchanged.
    - Write a concise body that summarizes the branch as a whole, even for a branch with a single commit.
        - Leave details to the commits.
        - Use these sections in this order, each with its heading alone on a line above its text, and blank lines between sections and before the trailers:
            - `Purpose:` the problem the branch solves or the need it meets.
            - `Approach:` how the branch achieves the purpose, in terms of behavior or design rather than code; include any alternatives rejected and why.
            - `Results:` why the purpose can be said to be achieved by the rebased branch, such as the key improvement of a performance change, tests added and passing, or behavior checked by hand.
            - `Limitations:` known limitations and work deliberately left out of scope.
        - `Purpose:` and `Approach:` are required; include `Results:` and `Limitations:` only when there is something real to report. Never invent content for any section.

### Remote repositories

- Do not push or open a pull request unless asked.
- Do not add `Assisted-by:` trailers, other attribution, or session links to pull-request descriptions.

## Decision records

The architecture decisions below say what holds now. Why one was chosen over others is recorded in `docs/decisions/`, one Markdown file a decision, in English, numbered in order (`0001-short-name.md`), with the sections Status, Context, Options, Decision and Consequences, each kept short.

- Write one only for a decision made by comparing several options, or one whose reasons are likely to be asked for later. Commit it on the branch that carries the decision out, and link it from the bullet below that states the rule.
- Keep each record to one decision, so that one can be superseded whole while those beside it stand.
- When a decision changes, leave the text of its record as it is: add a new record, and set the Status of the old one to `Superseded by` with a link to it.
- Until the branch that carries a record is merged, the record may be rewritten instead, as nothing was held to it yet. What was built and given up on the way is then one of its Options, with why.
- Past decisions need not be written up in bulk. One that is being reconsidered, or whose reasons are likely to be asked for, may be recorded afterwards. Its Status then gives the date it was decided and the date it was recorded separately, and a reason that cannot be confirmed is said to be unknown, never guessed.

## Architecture decisions

These follow from the philosophy above; keep them intact.

- A value some reader does not take is reported, never dropped in silence. A reader is any part of mory that reads the files: the web app's views, moried's listing, search and alarms, and the MCP tools. Whatever the web app writes itself, rather than as text typed into a note, every reader must take: a value set through the UI that some reader ignores, or a file it wrote that one of them refuses whole, is a bug to fix. A spelling only written by hand is another matter: one reader taking it is no reason to teach it to the rest, so the readers are not widened to take a new one. Wherever a note or a file under `.mory/` holds a value some reader does not take, though — a datetime one of them cannot parse, a key of the wrong type, a block one of them refuses whole — the health check page (`frontend/src/health.ts`) reports it, and an MCP tool refuses to write it rather than report success. `update_note` alone writes whatever it is given, the way to fix a file the other tools refuse; the one thing it does not change is a note's `created_at`, below. A reader that learns to refuse something gains its health check, and the MCP tools a refusal of it, in the same change.
- Notes are Markdown files with YAML frontmatter. `created_at`, `tags`, `events`, `task` and `table` are validated against `frontend/src/metadata-schema.json`; tasks and calendar entries are derived from that frontmatter, never stored as separate records. Day plans, below, are the one record kept apart from the tasks they name.
- `frontend/src/metadata-schema.json` is also what the note's editor helps with: the keys and values it offers in the frontmatter, and nowhere else in a note (`completionsAt` in `frontend/src/frontmatter-completion.ts`), what the sidebar's Frontmatter syntax says of them (`frontend/src/frontmatter-help.ts`), and the keys it marks as none mory reads all read it through `frontend/src/metadata-shape.ts`. So a key added to the schema needs a `description`, and `examples` where its form is not plain, each of which every reader of the key must take (`frontend/src/metadata-schema.spec.ts`); a key moried alone writes is `readOnly` and an older spelling `deprecated`, and neither is offered. The other mistakes it marks (`frontmatterProblems` in `frontend/src/frontmatter-problems.ts`) are found by the functions the health check page uses, never by a second copy of them: what the schema and a task's readers refuse by `frontend/src/metadata-problems.ts`, the rest by the calendar's own derivation. One kind has a second copy, since moried finds it in the file and the editor needs it in the text being written: fences the readers find in different places and keys the listing leaves out, `fence_problems` and `listable` in `backend/src/main.rs`, and the letters its YAML reader takes nowhere. `frontend/src/frontmatter-unread.ts` is their twin, held to them by `fixtures/frontmatter/`, so change one, change the other and run both halves. A check added to one is not taken up by the other of itself, so a new check of a single note's frontmatter goes in `metadata-problems.ts`, and both are made to ask it.
- A note's `created_at` is when moried made it, and no value sent with a note is that. `creation::held` (`backend/src/creation.rs`) says what a save writes, and `models::commit_save` applies it to every save, under the repository lock and against the blob being replaced, so the web app, the MCP tools and whatever is added later are held to it alike. A note being made is given the present time, as the first key of its frontmatter, and is refused if it carries a `created_at` of its own or frontmatter that does not read. A note being replaced keeps its time: text without the key has it put back, and another value, or a value for a note that has none, is refused, naming what the note holds. A note's time is the one the listing reads, after a byte-order mark or between fences with blanks after them as well, and only where the frontmatter of either side does not read so is a replacement written as sent, since that is how such a note is mended. A note is a Markdown file outside `.mory/`. A rename writes nothing, so it gives no note a time and changes none; but a file that is no note, such as a text file, holds whatever it was saved with, so a rename that would make a note of one carrying a `created_at` is refused (`creation::moved`, in `models::commit_rename_in_place`, which the note view's rename and `rename_note` both make), rather than the file rewritten. Nothing in the web app or the tools stamps one: each sends the note without the key, and reads what moried wrote from the answer, which a save gives where it is not the text it was sent. A note the web app begins from another, as Copy of this note does, or from a template is begun without the time that one holds (`withoutCreationTime` in `frontend/src/note-copy.ts`). The key is changed only by editing the file with Git, outside moried, which is the author's to answer for. A new task's time is written by `composed`, as part of the note it builds, and a note the web app uploads is held to `held` as any new note is (`models::commit_files`), refused alone, with why, where it carries a time of its own; any other uploaded file is committed as it is.
- Structure comes from the file paths. The note, task, and tag trees are derived from paths at read time rather than stored.
- A file that is not to be come upon among the others, such as the icons the rows of a table name, is kept in a hidden folder, one whose name begins with a dot ([why a folder](docs/decisions/0006-hidden-folder-keeps-a-file-out-of-lists.md)). The lists there are to look through leave out what is in one: the note tree, and the tabs of the Files view and the kinds of the file search but for All and those that list what is offered wherever it is, the templates and the events (`frontend/src/file-kinds.ts`). It is hidden from those lists alone: search, links, renames and the health page take such a file as they take any other. `.tasks/`, `.events/` and `.mory/` are the exception. They are hidden from the notes because other views draw what they hold, so a file in one is still listed, such as an image attached to a task under Media.
- What the web app can do to the notes, an MCP tool can do, and by the same code: MCP is one more interface to them, not a lesser one. So what an action changes and what it refuses is decided in moried, in a function the HTTP handler and the tool both call, never in the browser: moving a note in the note tree is `note_moves::plan` and `commit_note_move`, behind `POST /v2/note-moves` and `move_note`, one commit for the note and the files under it, under another note or into a folder, one no note covers or one the move makes, since Git keeps no empty directory, and the Move dialog asks moried, with `dry_run`, why a place cannot be chosen rather than work it out a second way. Moving a task in the task tree is the same, by `task_moves::plan` behind `POST /v2/task-moves` and `move_task`; the two plans share `note_moves::relocate`, each tree giving it the directory a file's children are in. Changing a day plan is `plans::apply` and `commit_plan_changes`, behind `POST /v2/plan-changes` and the plan tools. Changing a task is `changed` and making one `composed`, both in `backend/src/mcp/task_tools.rs`, behind `POST /v2/task-changes` and `POST /v2/tasks` (`backend/src/task_changes.rs`) and the task tools: the web app's editor sends only the fields that differ from the note it read (`changeOf` in `frontend/src/task.ts`), a status whole and what it emptied by name, where a tool is given the few things to change, and what comes of either is decided once. Deleting a task is `task_moves::removal` and `commit_task_delete`, behind `POST /v2/task-deletions` and `delete_task`: refused while anything is in the task's directory, where its subtasks are, since they would be left with nothing to say what they were part of. Renaming a file is `note_moves::rename` and `commit_rename_in_place`, behind `POST /v2/renames` and `rename_note`: a rename gives a file another name where it stands and says nothing of where it is, which is a move's to say, so the two never do one thing two ways. A note's children take the new name with it, in the same commit, so they stay under it, one commit for each rename, and the note view's Rename asks moried, with `dry_run`, about each name typed, as the Move dialog asks about a place. A task is renamed in the readable name before its UUID and keeps the UUID (`task_moves::keeping`), since the day plans name it by that one and its subtasks are in the directory it names; two files sharing a UUID, which only a file copied by hand makes, are told apart with Git. A file there of another extension with nothing under it is drawn as a task by its name alone, which no day plan or task tool reads, so it may leave the tree by a rename, as the health page advises, though it takes no other UUID. A note in `.tasks/` is given only a name the task tree takes (`task_moves::named`), and no name or folder holds a backslash, which Git for Windows reads as a separator; a file already named so is renamed or moved away all the same. `delete_note` and the files API still delete any file, a task's included, as the way to mend a tree that is already broken; the tool's description sends a model to `delete_task`.
- A note's title is its first top-level level-1 heading, ATX or Setext (`get_first_toplevel_rank1_heading` in `backend/src/main.rs`); a `# ` in a block quote or a list item is body. The task editor reads the same one (`extractFrontmatterH1AndRest`), as moried does where it changes a task's title or body (`backend/src/note_text.rs`), and says so of a note that holds text before it, which none of its fields shows and a save leaves where it is.
- A link in a note, and the address of an image, a frame or anything else it embeds, names a file of the repository as GitHub and VS Code read one: from the root after a leading `/`, from the note's directory otherwise, and never by the web app's address, which depends on where it is served. The rendered note gives each link the address of the page that shows its file and each embed the files API's address for it (`linkedFile` in `frontend/src/note-links.ts`, `useNoteLinks`), and the MCP instructions tell a model to write both so.
- The backend keeps a SQLite cache of the file listing, keyed by the commit it describes. It is disposable: delete it and it rebuilds.
- moried packs the repository itself (`backend/src/gc.rs`): each save writes the whole of the files it changes, and libgit2, unlike Git's commands, never packs them. It looks once a day, and runs `git gc` by the rules of `git gc --auto` or once the loose objects take 100 MiB, which Git, counting them alone, would not see. The only setting is Git's own: `gc.auto` set to 0 in the repository turns it off. It deletes no commit or file that nothing refers to any more, which takes a `git gc` by hand: libgit2 may just be saving one again. It packs only where the disk has the room to write what it packs anew, and deletes what a gc that failed left of a pack, since a disk that is full refuses every save. A gc runs beside the saves and may be in the way of one for a moment, so whatever writes to the repository does it through `models::write_blob` and `models::commit_index`, which try again, and makes a change of it through `models::changed`, which makes the whole of it again where a push moved the branch meanwhile.
- A file's time in the listing is the newest commit that wrote it, passing over a commit with a `Mory-Migration:` or `Mory-Maintenance:` trailer, anywhere among the trailers in its last paragraph (`attribute_times` in `backend/src/main.rs`). A migration rewrites notes into the shape a newer moried reads, which this app does instead of keeping code to read the old one, and maintenance is other bulk upkeep that changes no note's meaning, such as recompressing images; neither is the user editing those notes, so neither may list them as recently changed. Commit every such change with one, saying what it was: `git commit --trailer 'Mory-Migration: task-model-v2'`. A file such a commit renamed keeps its old name's time, and one only such commits wrote keeps the newest of theirs. Moving a file is not writing it either, whoever commits the move: a file added with the blob a deleted one had keeps the time of what last wrote it under its old name, so renaming a note does not list it as recently changed. A rename that changes the content too is an edit. Neither cache dates a file again while its content is unchanged, so a change to which commits count bumps `ENTRY_SCHEMA_VERSION`, as does marking commits already in a history; push such a rewrite before the moried that bumps it first starts, since a rewrite that keeps every tree only moves the cache's label.
- `GET /v2/entries` serves the listing together with its commit ID and `ENTRY_SCHEMA_VERSION` as `schema`, and serves only the changes when given `since` with that same `schema`. A delta names only files whose content changed, so a listing taken under another schema, or from a moried too old to say one, is replaced whole: bumping `ENTRY_SCHEMA_VERSION` reaches every browser's copy without touching the IndexedDB version.
- The frontend files store (`frontend/src/stores/files.ts`) is the single entry point for file operations. Every consumer reads the one shared listing from it; nothing calls the entries API or IndexedDB directly.
- A session that expires takes nothing from what is open. The login is drawn over it, with the listing kept in memory and only what the browser stores of it removed, so an editor still holds what was typed in it; signing out on purpose drops the listing from memory too, in the tab that does it. What the reader asked for and moried refused with 401 is asked for again after the login, by `whileSignedIn` (`frontend/src/signed-in.ts`), which the files store puts every read and change of a file through, so a view answers for no such refusal of them; a request made round that store at the press of a button goes through it as well. One made in the background, as the assessment of a title being typed is, does not: the login would take the focus from what is being written.
- A task's `due_by` and `deadline` are drawn as events too, derived from the same listing by `taskDatesFromEntries` in `frontend/src/events.ts` rather than from an `events:` block. Each has its own colour, configurable under `task_dates:` in `.mory/calendars.yaml`.
- A task's urgency is derived, never stored. It measures the nearer of `due_by` (the soft target) and `deadline` (the hard cutoff), or the `deadline` once `due_by` has passed, in lead times — the task's own `lead_time`, else the longest `.mory/tasks.yaml` sets under `lead_time_by_tag` for one of its tags, else its `default_lead_time`, else 7 days — and `available_from` says whether it can be started yet. An open task is at least as urgent as its most urgent open subtask, and a task with subtasks has as its progress the share of its leaf subtasks that are done, canceled ones left out. `frontend/src/urgency.ts`, with `urgency` and `progress` in `frontend/src/stores/tasks.ts`, works these out for the web app; the MCP server holds a second copy, described below. The keys the older task model stored — `urgency`, `progress`, `scheduled_dates`, `start_at` and a numeric `importance` — are read as their replacements or not at all. Nothing drops them: a change of a task is made in place, so one stays until its replacement is set, as setting `available_from` removes `start_at`, or until it is removed by hand.
- A time written without an offset, and a bare date where it has to become a moment, is read in moried's zone (`urgency::local_zone()`: the one `TZ` names), wherever it is read: the alarms ring in it, the MCP tools read in it, and the web app asks for it at `GET /v2/zone` (`useZoneStore`) and reads a task's dates and a time typed without an offset in it. A note then means the same moments in every browser. Only what is shown is in the reader's zone. The calendar is the one exception left, reading in the reader's zone until it draws what moried expands.
- `.mory/tasks.yaml` holds the task settings: `default_lead_time`, `lead_time_by_tag`, `default_estimate`, `estimate_by_tag`, `work_hours`, `status_colors` and `saved_searches`. The task data the old model kept there is frozen in `.mory/tasks-v1.yaml`; a `tasks.yaml` still holding it has its settings ignored, and the web app says so.
- A saved search (`saved_searches:`, a list of a `name` and a `query`) is a search of the task tree kept under a name, a view of the tasks the sidebar lists in place of the whole tree, chosen in a picker above it, in the words and `#tags` its search field takes (`parseTaskQuery` in `frontend/src/task-tree-filter.ts`). It finds tasks by their own title and tags and lists each with what is under it, a task found under another beside it rather than again under it (`savedSearchForest` in `frontend/src/saved-searches.ts`), so the areas of work at any depth are seen side by side without giving a task a second parent. A `-#tag` leaves out each task carrying the tag and everything under it, there, in the tree's search field and among the Plan and Schedule views' candidates alike, since a tag is mostly on a project or an area rather than on its steps; with nothing else asked for, a search lists the tree as it stands less those branches. It changes no task, so the web app alone reads it, as it alone reads `work_hours`, and the Tasks view writes it in place, through the task settings store, as the settings write `status_colors`.
- A task's `estimate` is how long the work that is left takes, in hours and minutes (`3h`, `90m`, `1h 30m`), and is apart from its `lead_time`: a lead time is how far ahead of its date a task wants starting, in days on the calendar, and says nothing of the work. One without an estimate takes the longest `.mory/tasks.yaml` sets under `estimate_by_tag` for one of its tags, else its `default_estimate`, else an hour, the order a lead time is resolved in, and is drawn as a guess. So is one whose estimate the web app does not read, which the health page reports: the schema's pattern alone passes more digits than JavaScript holds. `estimateMinutes` in `frontend/src/estimate.ts` reads one, and `backend/src/estimate.rs` is its twin, for `create_task` and `update_task` to refuse one the web app does not read; `fixtures/urgency/estimates.json` holds the two to each other. The planning settings themselves, `work_hours` (`09:00-18:00`, the span of the day work is planned into) included, are read by the web app alone: moried plans nothing by the clock.
- When in a day a task is worked on is derived, never stored. The Plan view (`frontend/src/components/TaskPlanView.vue`) pours a day's tasks, in the order its plan lists them, into the time its events leave within the hours worked, from the present moment on today (`flow` in `frontend/src/planner.ts`): a plan that slips moves on by itself rather than standing wrong until it is redrawn, and what the day has no room for is said rather than dropped. The order is the reader's and is kept, so a task that does not fit a stretch is cut there and goes on after the event, unless either piece would be under 30 minutes. A whole-day event takes no time: it says what kind of day it is, not when in it anything happens. A planned entry with a result, or whose task is over, is no longer poured. The view reads its events as the calendar does, in the reader's zone, until both draw what moried expands.
- Which tasks are worked on which day is a day plan, one file a month in `.mory/plans/YYYY-MM.yaml`: each date maps to an ordered list of entries, each naming a task by the UUIDv4 its file name ends with and carrying a `result` (`worked` or `missed`) once one is recorded. It is kept by day rather than as dates in each task's frontmatter for two reasons: what a day holds is read from one file instead of by checking every task, and a day holding its tasks as a list records their order. `worked` records effort that day, not completion. An entry says nothing of whether the task was planned ahead or came up on the day: work done on a day is logged there with a result in one change, on the entry already there or on a new one, so what was planned and what came up are one kind of entry, and either may be worked or missed. Entries once said which they were, under `origin`, which no reader takes now; a `Mory-Migration: plan-entry-origin` commit removes it from a repository. A month that does not read cleanly is refused whole, never rewritten without what it could not read. Only moried changes a plan: the web app and the plan tools each ask it for a change -- plan a task, with a result or without, record a result, take a task off a day, move an entry, collect what was left undone -- and `plans::apply` alone says what that comes to, so a plan is changed the same way whichever asks. `commit_plan_changes` reads the months from HEAD and writes them under the repository lock, so nothing lands in between, and the changes asked for together are one commit or none: a move across a month's end, a task set down for the day and planned on the next, and collecting from every month there is. `update_note` can still replace a month whole, as it can any file `read_note` returns whole. `frontend/src/plans.ts` and `backend/src/plans.rs` read a month alike, held to each other by `fixtures/plans/`, which also holds the web app to reading what moried writes. A change writes a whole month, so a month written by hand loses its comments and its own layout on the first change to it; a month a change leaves saying what it said is not written.
- An event may name a category (`category: meeting`), configured under `categories:` in `.mory/calendars.yaml` with a default `color`, a `name` template (`[MTG] {{name}}`) and `alarms`. A category changes how an event is drawn and when it rings, never when or where it happens, so the note still says everything about its events on its own. A nested id (`meeting/1on1`) takes each field it leaves unset from its nearest configured ancestor, but must be configured itself, so a misspelt one is reported rather than drawn as its parent. `resolveCategory` in `frontend/src/events.ts` is the one place this is worked out, with one exception: `backend/src/alarms.rs` walks a category's lineage for `alarms` too, because it is moried that rings them. `fixtures/calendar/calendars.yaml` and `notes/alarms.md` hold that second copy to the first.
- A table is records of one kind, such as purchases, kept one a line in a CSV file, with the types of its columns in the `table:` block of the note named alike beside it: `item.csv` and `item.md`. The rows open in a spreadsheet, pandas or any editor, and what they mean is read beside them; the note's text is the table's own. `tables::read` alone says what a cell may hold and `tables::commit` what a change comes to, for the web app (`GET /v2/tables/*path`, `POST /v2/table-changes`) and the table tools alike. Changes sent together are one commit or none, and only the cells they name are rewritten, so a file a spreadsheet wrote keeps its quoting and line ends. A row has no ID: a change names the version of the table it was read from and the row's place there, and is made of the row that reads the same now, or refused. A `relation` holds the text of another table's `key` column rather than an ID, so that the file reads by itself; renaming a key renames it wherever a relation names it, in the same commit, and a row a relation names is not deleted. A `note` cell holds the path of an ordinary note about the row, and an `image` cell that of an image, which is drawn in the row and larger in its dialog ([why a file](docs/decisions/0005-image-of-a-row-is-a-file.md)), fetched as the thumbnails of the Files view are, a few at a time and once in sight (`frontend/src/image-turns.ts`), since moried converts most images as it serves them; narrowing the rows by words, in the web app and by `containing` of `read_table`, looks in no such path. A checkbox that is `required` and has no default is asked in the dialog as Yes or No with neither chosen, and moried refuses a new row that does not say, since one left unticked does not tell a no from one forgotten ([why](docs/decisions/0003-required-checkbox-is-asked.md)). Moving or renaming the table's note takes its CSV files along, and the paths that `to`, the cells of `note` and `image` columns, and the `default`, `set` and `where` given for such a column hold follow whatever they name.
- A table goes on in another CSV file once its last is over 256 KiB (`rows::FULL`), `item.2.csv` after `item.csv`, since Git keeps the whole of a file at each commit that changes it ([why by size](docs/decisions/0004-table-goes-on-by-size.md)). The files are one table everywhere, which `item.csv` alone names, and a number, from 2 to 999, says only the order. A change writes the file its row is in, and nothing is moved between files. The version of a table is its file's, or, of several, the ID of a Git tree naming them (`Files::version`), by which the rows of an older version are found. Which files are a table's is read twice, by `Files::numbers` in `backend/src/tables.rs` and by `declaringNoteOf` in `frontend/src/tables.ts`: `fixtures/tables/files.json` holds the two to each other, so change one, change the other and run both halves. `item.2.csv` beside a note of its own name that declares a table is that table's, so a save, an upload, a deletion or a rename by which rows would go from one table to another is refused (`tables::keeping`, `tables::carried`).
- A column of a table may be a formula (`gross: =weight * boxes`), worked out by moried alone (`backend/src/tables/calculation.rs`) as the table is read and written nowhere: the CSV file holds what was recorded, and a column it has of a formula's name is not read. A name after a dot follows a relation (`=item.price * amount`), and `sum`, `count`, `min`, `max` and `average` with a table's file first are of the rows of that table that name this one. What cannot be worked out for a row, from an empty cell or by a division by 0, is empty, as nothing is known of it. The web app parses no formula, so there is no second reader of the language: its schema takes any text beginning with `=`, and what is wrong inside is said by the table, the health page and `create_note`.
- `views` of a table say which rows are listed, in which groups and with which sums; the first is what the table opens in. A view is worked out twice, by `frontend/src/tables.ts`, so that narrowing the rows changes the sums at once, and by `backend/src/tables/arrangement.rs` for `read_table`: `fixtures/tables/views.json` holds the two to each other, so change one, change the other and run both halves. A choice pressed in a row narrows what the view lists to the rows that hold exactly it, where the words typed above the table find every text they are part of. `actions` begin a new row from given values, and `row_actions` from a row that is there, its formulas worked out by moried and sent with the table. Every action begins it by one rule: a column has what `set` gives it, else its default ([why the default](docs/decisions/0001-row-actions-begin-from-defaults.md)), and `=weight` alone gives it what the row holds, as recorded ([why under `set`](docs/decisions/0002-row-actions-set-all-they-give.md)); `edit` only chooses the fields shown first. Either only fills the dialog in, which its reader sends as any row added, and `tables::act` adds the same row for `run_table_action`. The dialog has the row's actions as the list does, a new row's too: the row it holds is written first, and the next begun from it in its place, so recording one after another is an action, and the dialog has no button of its own for it. An action with a formula waits there for moried to have the row, since what it sets is worked out there, as does one that gives another table what this row holds, which may name the row; any other goes on at once. A table moved or renamed is followed by the formulas and the `into` of the actions that name it, as by the relations.
- `search` of a table names the columns its rows are found by in the search of the notes, and a table without it keeps its rows out ([why it has to say](docs/decisions/0007-table-says-what-its-rows-are-found-by.md)). Each row is one passage, of the kind `row`, whatever its length: `tables::searched` reads them as the index is brought up to a commit, and only those of the files that changed, or whose note has other frontmatter now. The first of the columns that is not empty names the row in what is found, and the others are its text. A row is known by what it holds there and by its table's key, never by the file or the place it is in, so a row added leaves the others as they were embedded; two that read alike are found as one, the last, where no key tells them apart. The best notes and the best rows are looked for apart (`Among`), taken in turns but where they are ordered by meaning alone (`fuse_rrf`), and each has at least half the places of a result (`diversify`), or a table of thousands would leave the notes out. The Search view lists each row by itself and links it as `routeForRow` in `frontend/src/file-route.ts` writes it, by its key or else by its place and its name, and the table opens it wherever `placeSought` finds it by then. A formula, a note, an image and a checkbox are refused under `search` by both readers of a schema: `why_not` in `searched.rs` and `unsearchable` in `metadata-problems.ts`.
- What a table's schema or cells hold that is not read is said rather than dropped: the cell is shown as written and, among the first 500 of a table, marked, the health page lists it (`GET /v2/tables`), a change may leave it but not write it, and `create_note` refuses a schema not read whole, where `update_note` writes it as it does whatever it is given. A column only the CSV file has is text; one only the schema has is added to the file by the first change that writes to it. The two readers of a schema are moried and `frontend/src/metadata-schema.json` with `metadata-problems.ts`, which reads the defaults, for the editor's help and marks, held to each other by `fixtures/tables/schemas.yaml`.
- The web app keeps each table it has read in IndexedDB beside the listing, under keys of its own, and shows that while it asks moried whether it still holds, so a table opened again is there at once; `e2e/tables.spec.ts` holds 10,000 rows to 0.3 s, or to 1 s on the slower machines of CI. That copy goes with the listing's when a session ends. After a change it is sent only the rows of the files that changed: it names the rows it holds by a tag moried gave for each file (`View::partial`, `assembled` in `frontend/src/tables.ts`), a digest of the rows as they are shown, since a formula may change them where their file did not. Only the rows in sight are drawn. A row added is shown at once and sent in turn (`frontend/src/stores/tables.ts`), since recording several must not wait for the network; a change of a row waits for moried's answer. Each row added names the version the change before it left, since moried takes one that reads as a row added since the version named for the same one sent again, and adds nothing; the reader is told so, and asked before the page is left with rows unsent. The note tree lists a table by its note alone, as new as the newest of its files.
- Event alarms are Web Push. A service worker cannot wait for an event — Chrome stops one idle for 30 seconds, timers and all — so `backend/src/push.rs` sends each alarm at the time its note asks for and the worker only shows it, saying when the event starts: moried sends the moment, and the worker, which is in the reader's zone and locale, puts it in words. A time without an offset rings when it comes in moried's zone, in every browser, so a subscription carries no zone. The VAPID key pair is derived from `MORIED_SECRET`, so rotating the secret ends every subscription along with every session. Subscriptions live in `cache.sqlite`, and every page load registers its browser's afresh, so the table is as disposable as the rest of the cache. moried may be run logging at debug, where `sqlx` logs every statement, so the scheduler keeps the listing and the subscriptions in memory: an idle minute must not touch the database. The calendar configuration is read from git, with the listing, whenever a sync says either moved. An alarm before its occurrence is only found if the window the scheduler expands reaches that far, so each reload works out how far any alarm in the listing and the configuration rings (`alarms::Reach`) and widens the window by it.
- Alarm timing has layers, and the first that is set wins. For an event's occurrence: its own `alarms` (an override, an instance, or the event for a lone start), the event's, its category's, the configuration's `alarms.timed` or `alarms.all_day`, then the built-in default — at the start if timed, never if all-day. For a task's date: `task.alarms.due_by` or `.deadline`, then the configuration's `alarms.due_by` or `.deadline`, then nothing; a task that is done or canceled never rings. `[]` silences, and an empty value is not set and inherits, as an empty `category:` does. An entry that is not an alarm is dropped, the rest of the list stands, and the web app reports it: for a note, where the note is drawn, and for `.mory/calendars.yaml`, in the Calendar's error alert, since the next save of anything would erase it unannounced. The grammar's twin is `frontend/src/alarms.ts`, and `fixtures/calendar/` holds the two to each other. `writeCalendarConfiguration` in `frontend/src/calendar-configuration.ts` rewrites the whole file from what it holds, so it must carry `alarms` or the next save of anything deletes it; a task's are safe from that, since a task is changed in place.
- External calendars are subscribed in `.mory/calendars.yaml` and served by `GET /v2/imported-events`. Their events are read-only and never stored: they are a live view of someone else's calendar, so the repository is deliberately not their home. Converting one writes an ordinary note under `.events/`, which then shadows the imported original by `ical.uid` — or by `uid` and `recurrence_id` together, when the note claims a single occurrence.
- `.mory/calendars.yaml` is written by hand as well as by the settings, and both components read it, so they read it alike and leave nothing out unannounced. Each subscription is read on its own, as `read_subscription` in `backend/src/main.rs` and `calendarSubscriptionOf` in `frontend/src/calendar-configuration.ts` take one: a mapping with a text `id` and `url`, a text or empty `name` and `color`, and an `enabled` of `true` or `false` — no reader takes `off` or `yes`, which YAML reads as text. One that is not is left out by both and costs nothing else: the other calendars, the categories and the alarms are read as ever, and the imported events name it in `configuration_errors`. The settings keep it as written on their next save, since it holds a feed's address and the id converted notes name it by; everything else they do not read, they report and that save drops. Only a file that is not YAML, or not a mapping, is refused whole. Text is what moried's YAML reader takes for text, in both: the web app reads and writes the file with `MORIED_SCALARS` from `frontend/src/frontmatter.ts`, so `017` is text and `0b101` a number to each, and a name such as `0b101` is written quoted. `fixtures/calendar/configurations.yaml` lists, by where it is, each value one reader leaves out, which the health page reports, `create_note` and `update_note` refuse to write and a rename, the web app's or `rename_note`, to give a file that name (`backend/src/calendar_config.rs`, in `commit_rename_in_place`).
- The task assessment's prompt is `.mory/task-assessment.md`, the whole file, or `DEFAULT_TASK_ASSESSMENT_PROMPT` in `frontend/src/task-assessment.ts` where there is none or it is blank. The web app sends it with each `POST /v2/assess-task`; moried adds the task, today's date and the titles above it, and holds the answer to its shape with Structured Outputs (`assessment_response_format`), so no prompt can leave the editor with an answer it cannot parse. The prompt may say what each part of the answer should hold, never its JSON. Saving the default deletes the file, so the default can still improve.

## The MCP server

`moried` serves MCP at `{MORIED_ROOT_PATH}v2/mcp`, so Claude and ChatGPT can reach the notes as a
connector added by URL. It is off unless `MORIED_PUBLIC_URL` is set: without it neither the MCP
route nor the OAuth routes are registered.

Tools call the same internal functions the HTTP handlers call — `search::run_search`,
`find_entry_blob`, `AppState::save_note` and the rest — so an MCP read sees the listing the web
app sees and an MCP write is an ordinary Git commit. When a handler holds logic a tool needs,
extract it rather than writing a second copy; that is why `run_search` and `v2::imported_events`
exist as separate functions from the handlers that call them. A tool that edits what it has read
-- the task and event tools -- commits only if the file is still the blob it read
(`AppState::save_note_checked`), so a save the web app made in between is never overwritten, and
the plan tools read and write under one lock (`commit_plan_changes`). `update_note` replaces the
whole file, with what a model read some turns ago, so it asks for the `version` `read_note` gave
with that -- the blob's ID -- and is refused, through the same checked save, where the note is no
longer at it; `create_note` and `update_note` answer with the version they left. The web app's
note view saves the same way, over the version it read (`files.writeNote`), and asks its reader
only once moried has refused. Nothing the web app read without its version -- an answer that
carried no ETag, which moried always sends but what stands between may drop -- is written
unchecked, as a save naming no version would be, and a reader refused one is told why: the note
view compares such a note with what is there before saving over the version that finds, as it
does once refused, the settings refuse to save over such a file (`ReadWithoutVersion`), and the
task editor names `absent` for such a task, which moried refuses. A deletion names the version as well, where whoever asks has read
the file -- `delete_note` and `delete_task` given the `version` `read_note` gave, the task editor
with the task it shows, the settings with the prompt they hold -- and `commit_delete` and
`commit_task_delete` leave a file at another version (`models::Stale`, a 412); a deletion from a
listing, as the Files view makes one, names none and removes what is there. Every door that reads
a version, the tools', the web API's and `If-None-Match`, reads it one way
(`models::version_named`): a version names its blob however it is spelt, quoted or bare, marked
weak by a proxy or not, in either case. A blank one names none: a door that needs one refuses it as
one left out, and a save or a deletion as a version the file is not at, rather than make it
unchecked. `update_note` also refuses a file `read_note` does
not return whole -- one longer than it returns (`MAX_NOTE_BYTES`), an image, or text not in UTF-8:
a model cannot have read that one whole, so what it sent back would delete the rest. It and
`create_note` also refuse a `.mory/calendars.yaml` holding a value moried or the web app leaves
out, naming each: written, it would look set and do nothing. `rename_note`, as the web app's
Rename, refuses to give such a file that name.

`upload_file` puts a file that is not a note in the repository, through the upload the web app
makes (`AppState::save_files`), so a file is written only where there is none, by either, and a
refused file is refused with what to do instead. The web app's upload takes a note too, given its
`created_at` there as any new note is (`creation::held`). What it
adds is for the way the bytes arrive, in base64 written out by a model: a payload cut short or
altered would be stored under its name and only fail to draw, so `uploads::check` holds a PNG to
its chunks' checksums and a JPEG, GIF, WebP or PDF to how it begins and ends, and a file is at
most 1024 KiB. It takes no note, which `create_note` writes, and nothing under `.tasks/`,
`.events/` or `.mory/`. There is no fetching a file by URL: the web app has none, and it would
have moried ask for whatever address a model was handed.

**OAuth artefacts are stateless JWTs** signed with `MORIED_SECRET` and told apart by a `typ`
claim (`mcp_client`, `mcp_code`, `mcp_access`, `mcp_refresh`). A registered `client_id` is itself
a signed JWT carrying that client's redirect URIs, so registration stores nothing. Nothing lands
in `cache.sqlite`, which may hold only disposable data. The price: there is no revocation list,
so cutting a client off before its token expires means rotating `MORIED_SECRET` — which ends the
web session too.

**Frontmatter is edited in place, never regenerated.** `mcp::frontmatter` finds a key's line,
changes that line, and leaves every other byte alone; `serde_yaml` then parses both the intended
result and the edited text, and the edit is refused unless they are the same value. Re-serializing
was tried and rejected: a `serde_yaml` round-trip reproduces hardly any note byte for byte, and a
post-processor tuned to a house style mends only some of the rest, because what they lose is
comments, block scalars and flow-style entries rather than formatting. A list of occurrences is
edited an item at a time for the same reason, so the items around one keep their lines, flow style
and comments included: an event's `instances` or `times` is where a series kept by hand is, and
setting the list whole would rewrite all of it. `tests::frontmatter_edits_a_real_corpus` measures
the in-place editor, and is ignored by default; point `MORY_CORPUS` at a repository of notes and run
it whenever that module changes.

A note is edited only between fences that are lines exactly `---`. One whose frontmatter the
listing reads after a byte-order mark, or behind a fence with white space after it, is refused
(`frontmatter::check_fences`): an edit would put a second block above it and turn the note's own
keys into text. YAML's `...` closes nothing, as the listing takes no such line for a fence. Neither
spelling is taught to the editor, which would only spread it; the refusal says to fix the note
as text, as every refusal of this editor says what to do instead. The web app's task changes are
edited here too and show a refusal as it comes, so each names the way there -- the note's own view
-- beside `update_note` and a hand edit (`frontmatter::AS_TEXT`).

A path under `.tasks/` must keep the UUIDv4 naming the web app derives the task tree from
(`taskUuidOf` in `frontend/src/task-forest.ts`), which leaves a task named otherwise out of it,
and `.mory/tasks-v1.yaml` is read-only through MCP — legacy YAML using anchors and aliases that a
rewrite would silently expand into independent copies.

`list_events` returns each event as declared, for editing it, together with the occurrences of it
that start in the window, which `note_events` expands as the calendar does. It did not expand
rules while a Rust expander for notes would have had nothing comparing it to the frontend; once
`fixtures/calendar/notes/` held `note_events` to `eventsFromEntries` for the alarms, it was made to
expand them on purpose. It names each event as the calendar does (`note_events::declared_events`):
by its key, a key that is a number or a boolean by its text, and an item of an `events` written as
a list by its place in it. The event tools find an event only by a key that is text, as the
in-place editor edits one, so they refuse a call where the event is one of those, saying to quote
its key or write `events` as a mapping (`event_tools::check_reachable`), rather than answer that
the note declares no event of the name `list_events` gave. They refuse one keyed by text beside a
key named alike too, as the listing keeps only the later of the two. The editor is not taught such
keys: one quoted, or a list made a mapping, is drawn as before and edited by the tools.

The event categories are returned the same way: as `.mory/calendars.yaml` declares them, never
applied to the events. Resolving them in Rust would be a second copy of `resolveCategory`.

The global `alarms:` block is returned the same way, as declared. Resolving which alarms an event
rings at would be a third copy of the precedence above.

`list_events` does return each task's `due_by` and `deadline` inside the window, under
`task_dates`, because the calendar draws them as events. Nothing there is expanded, but
`task_dates_in_window` is still a second copy of which tasks and values `taskDatesFromEntries`
accepts, in another language: `fixtures/calendar/tasks/` holds it to `taskDatesFromEntries` for
which dates fall in the window, as the note writes them, and which are finished, so change one,
change the other and run both halves. `alarms::task_dates`, which the scheduler rings from, is a
third, and the same fixtures hold it to `taskDatesFromEntries`: which dates ring and what they ring
at, under the configuration's alarms and without. `task_dates_in_window` takes a value's leading
`YYYY-MM-DD` where `dayjs` reads more, such as `2024-8-9` or `2024-02-30`, so the fixtures keep to values
both read. The two Rust sides at least agree with each other about which notes and which fields:
`tasks::task_of` and `tasks::date_texts` decide that, and what is left to each is the test of a
value, the leading `YYYY-MM-DD` for the window and the stricter reading `dayjs` gives for the
scheduler, which also skips a finished task.

`list_agenda` is the tool for what is on. It lists the occurrences `note_events` expands, the
imported events `v2::imported_events` returns and each task's dates, in one zone and in order, so
nothing is expanded a second way, and each occurrence ends where `note_events` ends it, which `ends`
in `fixtures/calendar/notes.json` holds to the calendar. What it adds is the calendar's rule that a
note converted from an imported event is drawn in its place, a copy of `mergeImported`'s with one
difference: the claim is read from the notes' `ical:` blocks rather than from the occurrences
drawn in the window, so a note that moved its occurrence out of the window still hides the
original, where the calendar's merge brings it back. It merges nothing else: the same meeting on
two calendars is two items, and telling them apart is left to the model. A task's dates are read
as the scheduler reads them, through `tasks::task_of`, `tasks::date_texts` and
`note_events::task_date_start`, and kept when the day each falls on in the zone asked for is in
the window, as `taskDateEvent` keeps them, finished tasks included.

Both `list_agenda` and `list_events` read a time a note writes without an offset in moried's zone,
whatever `tz` they are asked for, as `update_event` and `list_tasks` read one: `tz` picks only the
days of the window and the offset each time is written with, and a whole day is its own date in
any zone. Reading it in `tz`, as the calendar reads one in its reader's zone, would let a model
that asks for UTC move a meeting by nine hours and then name an occurrence `update_event` cannot
find. The calendar still reads such a time in the browser's zone, so a reader elsewhere sees it
drawn at another moment than the tools give.

`list_tasks` returns each task's urgency and progress as the web app derives them, because a
model asked what to do next needs them and could not work them out from one task's block. That
makes `backend/src/urgency.rs` a second copy of `frontend/src/urgency.ts`, and `derived_task` in
`mcp/tools.rs` a second copy of `urgency` and `progress` in `frontend/src/stores/tasks.ts`:
`fixtures/urgency/cases.json` holds the first pair to each other and `hierarchy.json` the second,
so change one, change the other and run both halves. A task's dates, and an event's `start`,
`until`, `exclusions` and the `start` of an occurrence it lists, are refused unless
`urgency::is_written` takes them: a bare date or a datetime carrying its offset, the convention
below, spelt as every reader of one takes it -- no fraction of a second, which the calendar and the
alarms draw nowhere, no year before 1000, since they or the task editor's date field read one before
100 in the 1900s and the calendar draws a bare date in the rest nowhere, and no white space around
it, which hides a bare date from the calendar or makes it midnight in that field; the task editor
holds a date changed in it to its twin, `isWrittenTaskDate`, the same way. A status the editor
sends whole, as it does when any field of it changes, keeps a date the note's status of that kind
already holds, spelt as the note spells it, rather than refusing an edit of its other fields over
a time the reader did not touch (`status_changes` in `mcp/task_tools.rs`). `urgency::instant`,
which urgency is worked out with, reads one written without an offset too, in moried's zone, as
`taskInstant` does, and those other spellings as well.
An event's `end` may also be a time of day or a duration, as `normalizeEndTime` reads one. An
occurrence to remove is matched by instant (`note_events::instant_of`, the twin of `instantOf`), so
an older start written without an offset is read in moried's zone, and by whether it is a bare date,
since the calendar draws a whole day and midnight on it as two occurrences. A `repeat` rule an edit
leaves on an event is refused when `note_events::rule_fault` finds it is no rule against the event's
`start` -- an ordinal past what its period counts, `bymonthday` under `freq: weekly`, an `until`
before the start -- by the expander's own checks rather than a copy of them, so the tools write no
rule the calendar draws nothing of.

The task tools together change everything the task editor does, so that a task needs no
`update_note`: `update_task` its title, body, tags, status, importance, lead time and estimate,
`set_task_dates` its dates and their alarms, `move_task` its place and `delete_task` the task. A
title and a body are edited where they stand (`backend/src/note_text.rs`) as the editor reads
them (`extractFrontmatterH1AndRest`): the title is the first top-level level-1 heading and the
body what follows it, so the frontmatter and anything above the heading keep every byte. Each
result is parsed again and refused unless it reads back as asked, which is what catches a title
Markdown reads as something else. `create_task` takes what a new task can hold in the editor,
the alarms and every field of a status included, and is the one tool that makes a task:
`create_note` refuses a path under `.tasks/`, since a note there is a task and nothing it writes
is checked as one, and for the same reason no save, the note view's or a tool's, makes a file
there (`task_moves::saving`, in `commit_save`), no upload does (the same, in `commit_files`), and no rename
brings a file into `.tasks/` from outside it, since a rename changes only a file's name; within it, a file named
outside the convention is renamed into it to mend it. `update_note` still replaces a task whole,
as the way to mend one the task tools refuse to edit, and the web app's note view still opens and
saves one as text for the same reason. A body replaces what was under the title when the model read it, whole, as `update_note`
replaces a note, so `update_task` refuses one where the text under the title changed since the
version it names, which for a body is the one `read_note` gave with the text; a change since to
the title, or to anything else, is kept. It also refuses a body for a note longer than
`read_note` returns, as `update_note` refuses to replace one (`check_body_read_whole`): `read_note`
gives the version of such a note with what it returns of it, as the task and event tools need one
for every note the web app can change, and `list_tasks` gives every task's, so a version named is
no sign the note was read whole.

A task changed in part, rather than replaced, names the version it was made of and is checked for
what it sets rather than for the whole note: where the note has moved on, the change is made of the
note as it stands if what it sets -- its title, the text under it, `tags`, and each key under
`task:` it names, a status whole -- reads the same in the version named as now
(`task_tools::reads_alike`), and refused otherwise. A change elsewhere to something else is then
neither undone nor in the way, and one to what the change sets is not undone unseen.
`update_task`, `complete_task`, `cancel_task` and `set_task_dates` check a version so
(`check_version`), as the web app's task changes are checked (`task_changes::edit`): the editor's,
of the note it read, and a board's or the Plan view's, of the version the listing gave a task when
the view drew it (`TaskNode.version`), as they change what they list rather than a note they read,
and the listing may be taken again before a change is sent. Every change names one:
`POST /v2/task-changes` reads none without it or with a blank one, and the tools refuse one that
names none, since a change made of whatever the note holds by the time it arrives would undo,
unseen, what was changed there since its reader looked. A model names the version `read_note`
gave, or the one `list_tasks` gives each task from the same listing for a change made of what it
listed; a view drawn from a listing too old to carry one names one no note has, and its change is
refused as made of a note that changed. A change the note already says all of writes nothing and
says so, whatever version it names, so a call or a save made again after its answer was lost is
not told the task changed since. Each answers with the version it left, the web app's
(`task_changes::Written`) and the task tools' alike, for the next change of the task to name. A
deletion still names the whole file, as does `update_note`.

An event changed through the event tools names the version it was made of too, as the web app's
editor names the version it read with every save, and is checked for the event rather than for the
whole note: `add_event`, `update_event` and `remove_event` make the change of the note as it stands
where the event reads the same in the version named as now, and refuse it otherwise, one made or
taken away since included (`event_tools::check_version`). The event is weighed whole rather than key
by key, since what one of its keys means hangs on the rest: an exclusion on the rule's occurrences,
an occurrence added on the order of the list. A model names the version `read_note` gave, or the one
`list_events` gives each event for a change made of what it listed. As with a task, a change the
note already says all of writes nothing whatever version it names, and each answers with the
version it left. A change made again with the version it was made of finds the event as it left it
(`event_tools::says_already`), an occurrence it added or took away included, which adding or taking
away again would be refused for. An add says all of its event, as it makes one, so an event of its
name made since with more to it is not taken for the add made again, but refused as a change since.

The web app writes a task through the same functions. Nothing of a task is rendered in the
browser: the editor's save, a board's change of status or estimate and the quick add each ask
moried (`frontend/src/stores/tasks.ts`), which edits the note in place, so a save from the editor
changes only what the reader changed. A key the editor does not read, the text before a title and
the alarms of a date a note never gave are kept by not being asked for. Several tasks made
together, as the quick add makes an outline, are one commit or none (`commit_new_files`), and a
task is made under another only while that one is there, in HEAD or before it among them
(`task_moves::making`), so an editor for a new subtask left open while its parent is deleted or
moved cannot leave the subtask at the top of the tree.

A note in the task tree is a task by its path alone, whatever its frontmatter holds: the tree,
`TaskHierarchy`, the plans and `fixtures/urgency/hierarchy.json` count one without a `task:` block
or a status, and `list_tasks` lists it, with its `task` as written. Only its status is unknown
then. The web app draws it as Backlog, a status filter of `list_tasks` never matches it, and the
task editor opens it with Backlog to save (`readStatus` in `frontend/src/task.ts`) but refuses one
whose status is written in a shape no reader takes, since its save would replace that; the health
page reports both.

The table tools -- `list_tables`, `read_table`, `add_table_rows`, `update_table_rows`,
`delete_table_rows`, `run_table_action` and `add_table_row_note` -- read and change a table through
the functions the web app does, and name the version `read_table` gave with every change. A table is
made with `create_note`, by a note with a `table:` block: the CSV file comes with its first row.
`read_table` returns at most 500 rows of a call, and says how many there are, and names the CSV files
where there are several.

The plan tools change `.mory/plans/` as the web app does, each asking `AppState::change_plans`
for one `plans::Change`: `plan_task`, `record_plan_result`, `unplan_task`, `move_planned_task`,
which reorders a day too, and `collect_undone`. A change the plans already hold is refused rather
than committed as nothing. `collect_undone` collects onto today in moried's zone unless told the
day, where the web app names its own. `list_plan` names the tasks its plans list, since a model
holding only UUIDs would have to page through `list_tasks` to say what was planned.

## The `events:` frontmatter

An event is a base occurrence (`start`), a list of occurrences (`instances`, or its older spelling `times`), or a rule (`repeat`) with adjustments to what it generates — and may be more than one of those at once. Alongside `end`, `finished`, `color` and `note`:

- `repeat` — `freq` (`daily`/`weekly`/`monthly`/`yearly`), `interval`, `byday`, `bymonthday`, `bymonth`, `wkst`, `tz`, and at most one of `until` or `count`.
- `exclusions` — occurrences to remove. `overrides` — entries carrying `at` plus the changed keys. `instances` — occurrences with their own `start`.
- `location`, `url`, `name` (overrides the map key for one occurrence), and `ical` provenance.
- `category` — a category id from `.mory/calendars.yaml`. It belongs to the event as a whole: overrides and instances cannot change it.
- `alarms` — when it rings: a list of alarms, or one alone, on the event, an override or an instance. See below.

An alarm is a string, one of two spellings: an offset from the start, `[+-]N unit` (`-10m` before it, `+1h` after; `w d h m s` or `weeks days hours minutes seconds`), or a time on the start's day, `[[+-]N d|w ]HH:MM` (`09:00`, `-1d 18:00`). The sign is required unless N is 0, so `10m` is refused, not read as "after". `d` and `w` take whole numbers and move by calendar days in moried's zone, so `-1d` on a 09:00 event is 09:00 the day before across a daylight-saving change, where `-24h` is not. An all-day event starts at the first moment of its day. No alarm is more than a year from its start.

Three details are easy to get wrong:

- **Weekdays are three letters** (`wed`), not iCal's two (`WE`), and may carry an ordinal: `3wed` is the third Wednesday, `-1fri` the last Friday. Ordinals need `freq: monthly` or `yearly`. This is what separates "the third Wednesday of each month" from "every three weeks on Wednesday" (`freq: weekly, interval: 3`).
- **Datetimes carry their offset**, as a task's `completed_at` does, and dates are bare. The one exception is `repeat.tz`, an IANA zone name: a zone maps a date to an offset, so expanding a rule across a daylight-saving change needs the name and no offset can stand in for it.
- **Adjustments match by instant, not by string.** `2020-01-30 10:00:00-08:00` and `2020-01-30 10:00` are the same moment spelled two ways.

`<v-calendar>` cannot parse an offset — its regex has no offset group and it *throws* on a miss — so `frontend/src/events.ts` converts every datetime to naive local wall clock before it reaches the view. Nothing in the derivation may throw for the same reason: it runs inside a computed, so one bad value in one note would blank the whole calendar. Frontmatter is whatever the file said, so values are type-checked rather than trusted.

Both sides expand with `rrule` — the crate in `backend/src/ical.rs`, rrule.js in `frontend/src/recurrence.ts` — but sharing a library is not the same as agreeing. Conversion is where the two swap places, and a disagreement is invisible afterwards, because the note claims the series and the imported original stops being drawn. `fixtures/calendar/` and `frontend/src/differential.spec.ts` exist to compare them; both expanders passed their own tests while disagreeing about nearly every feed there. Change either one and run it.

A note is expanded twice as well: by `eventsFromEntries` for the calendar, and by `backend/src/note_events.rs` for event alarms and the MCP tools, which follows the frontend rule by rule, JavaScript's accidents included — an alarm at a time the calendar does not show, or a tool listing an occurrence it does not draw, is the same disagreement. `fixtures/calendar/notes/`, `converted/` and `frontend/src/note-fixtures.spec.ts` compare the two. Change either one, run both halves, and regenerate as `fixtures/calendar/README.md` says. The same goes for the alarms an occurrence resolves to, which `notes.json` records beside what it draws.
