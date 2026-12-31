//! The MCP server, mounted on the same axum router as everything else.
//!
//! Tools call the internal functions the HTTP handlers call, so an MCP read sees exactly the
//! listing the web app sees and an MCP write is an ordinary Git commit. There is no second
//! source of truth and no second cache.
//!
//! The transport is Streamable HTTP at `{MORIED_ROOT_PATH}v2/mcp`, which is what a connector
//! added by URL in claude.ai or ChatGPT speaks. `oauth::mcp_auth` sits in front of it, so by the
//! time a tool runs the request carried a valid access token bound to that exact URL.

use std::sync::Arc;

use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerInfo},
    service::RequestContext,
    tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        session::local::LocalSessionManager, tower::StreamableHttpService,
        StreamableHttpServerConfig,
    },
    ErrorData, RoleServer, ServerHandler,
};
use serde::Serialize;

use crate::models::AppState;
use crate::oauth::{AccessClaims, SCOPE_WRITE};

pub(crate) mod frontmatter;
mod event_tools;
pub(crate) mod task_tools;
mod plan_tools;
mod table_tools;
pub(crate) mod tools;

/// What every tool returns: one JSON object, as `structuredContent` and again as the text.
///
/// JSON rather than prose, because the paths in a result are what the next call is made with, and
/// a model has to be able to lift one out without guessing where it ends.
///
/// Both fields carry the whole result because clients disagree about which one reaches the model:
/// some forward only the text, some only `structuredContent`, and some both. Whichever a client
/// picks, nothing is missing from it -- every remark a result makes is a field of the object, never
/// a text block of its own. The text is compact rather than pretty-printed: a client that forwards
/// it pays for every byte of indentation, and one that cuts long results short cuts them sooner.
///
/// The text is encoded from `value` itself rather than from the object, because this crate's
/// `serde_json::Map` sorts its keys: a result's own order puts `path` before the `declaration`
/// it belongs to, and the explanatory `note` last.
fn json_result<T: Serialize>(value: &T) -> Result<CallToolResult, ErrorData> {
    let encoding_failed =
        |e: serde_json::Error| ErrorData::internal_error(format!("could not encode the result: {e}"), None);
    let text = serde_json::to_string(value).map_err(encoding_failed)?;
    let object = serde_json::to_value(value).map_err(encoding_failed)?;
    // Every protocol version up to 2025-11-25 takes only an object as `structuredContent`. Every
    // result here is a struct or a `json!` object, so anything else is a mistake in this module,
    // not something a caller sent.
    if !object.is_object() {
        return Err(ErrorData::internal_error("a tool result must be a JSON object".to_owned(), None));
    }
    // Not `CallToolResult::structured`, which would encode the object once more for a text block
    // in sorted order, only for it to be replaced.
    let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
    result.structured_content = Some(object);
    Ok(result)
}

/// A failure the caller should see and can act on.
///
/// MCP renders a tool-level error's text to the model and hides a protocol error's, so anything
/// the model could respond to -- a path that does not exist, a query it should rephrase --
/// belongs here rather than in an `Err(ErrorData)`.
fn tool_error(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

/// Whether the token this request arrived with carries a scope.
///
/// `mcp_auth` has already required `notes:read` and put the claims in the HTTP request's
/// extensions; rmcp passes the whole `http::request::Parts` through to the tool. A request with
/// no claims at all cannot happen behind that middleware, but it is treated as un-granted rather
/// than assumed granted: a write must never be the thing that depends on a `.unwrap()`.
fn granted(context: &RequestContext<RoleServer>, scope: &str) -> bool {
    context
        .extensions
        .get::<axum::http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<Arc<AccessClaims>>())
        .is_some_and(|claims| claims.has_scope(scope))
}

/// The refusal a write tool returns when its token is read-only.
fn needs_write_scope() -> CallToolResult {
    tool_error(
        "This connection was granted read-only access. Reconnect and approve the \
         notes:write scope to change anything.",
    )
}

/// The MCP server's view of mory. Cloned per session; `AppState` is itself a handle.
#[derive(Clone)]
pub struct Mory {
    state: AppState,
    tool_router: ToolRouter<Mory>,
}

#[tool_router]
impl Mory {
    pub fn new(state: AppState) -> Self {
        Self { state, tool_router: Self::tool_router() }
    }

    #[tool(
        name = "search_notes",
        description = "Search the notes by text, meaning, or regular expression. Returns the \
                       repository path of each match, which read_note then reads.\n\nThe rows of a table \
                       are found too, where its `table:` block names the columns to look in under \
                       `search`. Such a match has a `row`: the `table` it is of, its number there \
                       as `row`, its `key` and the `url` it holds, where it has them. `title` is \
                       then what the row holds in the first of those columns that is not empty, \
                       and `snippet` what it holds in the others, each cut short where it is long; \
                       read_table gives the whole of it, with `where` naming its key or \
                       `containing` a word of it.\n\nThe query \
                       language is small and deliberate: bare words match anywhere, `path:`, \
                       `title:` and `body:` restrict a term to one field, `+` requires a term \
                       and `-` excludes it, and \"a phrase\" matches words in order. Boolean \
                       syntax such as (a OR b) is not accepted.\n\nModes: `text` is the local \
                       index and is always available; `hybrid` needs embeddings enabled on \
                       this server and falls back to text with a warning when they are off or \
                       unavailable, where `semantic` fails instead; `grep` runs `git grep` over \
                       every text file, frontmatter and \
                       `.mory/` included. Start with `hybrid`, or `text` for an exact term.\
                       \n\nIn `grep` mode the query language above does not apply: the whole \
                       query is one case-sensitive POSIX basic regular expression. `.`, `*`, \
                       `[0-9]`, `^` and `$` work as usual, but alternation, `+`, `?` and \
                       groups need a backslash (`due_by\\|deadline`, `[0-9]\\+d`, \
                       `\\(high\\|low\\)$`); written bare they match themselves, so a pattern \
                       in another dialect finds nothing rather than failing.",
        annotations(title = "Search notes", read_only_hint = true, open_world_hint = false)
    )]
    pub async fn search_notes(
        &self,
        Parameters(args): Parameters<tools::SearchArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        tools::search_notes(&self.state, args).await
    }

    #[tool(
        name = "list_notes",
        description = "List the notes in the repository, newest first, with their titles, tags \
                       and task status. Optionally restricted to a path prefix such as \
                       `.tasks/` or `projects/`.\n\nThe repository holds a few thousand \
                       files, so this is always a page: pass the `next_offset` a \
                       result reports to continue. To find something specific, search_notes is \
                       the better tool.",
        annotations(title = "List notes", read_only_hint = true, open_world_hint = false)
    )]
    pub async fn list_notes(
        &self,
        Parameters(args): Parameters<tools::ListNotesArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        tools::list_notes(&self.state, args).await
    }

    #[tool(
        name = "list_tasks",
        description = "List the tasks under `.tasks/`, optionally filtered by status or tag.\n\n\
                       Each result carries the note's `task:` block as the web app reads it: \
                       its status, and whichever of importance (low, medium or high), \
                       lead_time, estimate, available_from, due_by, deadline and alarms it sets. Keys \
                       an older task model wrote are read as the web app reads them: a numeric \
                       importance as low (1 or 2), medium (4) or high (5) and 3 as unrated, \
                       start_at as available_from, and urgency, progress and scheduled_dates \
                       not at all.\n\nBeside it are two values \
                       derived from the tree, which no tool sets. `urgency.level` is overdue \
                       (the deadline has passed), target_missed (due_by has), urgent, notice \
                       or calm (within one lead time of the nearer date, within two, or \
                       further), or none (no date, or the task is done or canceled); an open \
                       task is at least as urgent as its most urgent open subtask. With the \
                       level come `reference`, the date it is measured against, `slack_ratio`, \
                       the time left until then in lead times, `actionable`, whether \
                       available_from has come, and `short_window`, whether available_from \
                       leaves less than one lead time before the date. `progress`, on a task \
                       with subtasks, is the percentage of its leaf subtasks that are done, \
                       canceled ones left out.\n\nStatuses are backlog, todo, in_progress, \
                       waiting, blocked, on_hold, done and canceled. A note in the task tree is \
                       a task by its path, so one without a `task:` block, or whose block holds \
                       no status, is listed too, with `task` as written (null where there is \
                       none); the web app draws it as Backlog, but a status filter matches only a \
                       status the note writes.\n\nEach result also gives the `version` the task \
                       was listed at. A change made of what this list showed -- completing, \
                       cancelling or rescheduling a task, or setting its status or estimate -- \
                       passes it, as one made of read_note passes that version: the task \
                       tools then refuse a change where what it sets has changed since.",
        annotations(title = "List tasks", read_only_hint = true, open_world_hint = false)
    )]
    pub async fn list_tasks(
        &self,
        Parameters(args): Parameters<tools::ListTasksArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        tools::list_tasks(&self.state, args).await
    }

    #[tool(
        name = "list_agenda",
        description = "List what is on over a window of whole days, as the calendar shows it: \
                       every occurrence the notes' `events:` declare, recurring ones expanded; the \
                       events of the subscribed calendars, less those a note converted from them \
                       stands in for; and each task's due_by and deadline. One list, sorted by \
                       start, every time in one zone. Use this to answer what is on, or when the \
                       user is free; list_events and list_imported_events are for editing and \
                       converting.\n\nAn item is listed if any part of it falls in the window, so \
                       one that began before it and runs into it is listed too, if it began at \
                       most 31 days before. A time carries the zone's offset, and a whole day is a \
                       bare date: an `end` that is one is the last day included. An item without \
                       `end` has none.\n\n`source` says where each comes from. A `note` item \
                       carries its `path` and `event`, the key update_event edits it by, its \
                       `category` id, and `finished`; update_event also needs the note's \
                       `version`, which read_note and list_events give with the event as \
                       written. An \
                       `imported` one carries the subscribed `calendar` and its \
                       `calendar_name`, and is read-only; the calendar's \
                       `description` in `calendars`, where the user wrote one, says whose events it \
                       holds. With `details`, it also carries its description as `note`, its link \
                       as `url`, and its `uid` and `recurrence_id`. A `task` one carries its \
                       `path`, which `field` it is, and the task's `status`, which is settled when \
                       done or canceled. The same meeting on two calendars is two items, and \
                       nothing is merged. Names are as written, without a category's template. A \
                       note's own description is in the note, which read_note returns.",
        annotations(title = "List agenda", read_only_hint = true, open_world_hint = true)
    )]
    pub async fn list_agenda(
        &self,
        Parameters(args): Parameters<tools::AgendaArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        tools::list_agenda(&self.state, args).await
    }

    #[tool(
        name = "list_events",
        description = "List the calendar events the notes declare in their `events:` frontmatter, \
                       over a window of whole days, each with its declaration as written and the \
                       occurrences of it that start inside the window, as the calendar draws them: \
                       a `repeat` rule's expanded, with its exclusions and overrides applied. An \
                       event with none in the window is not listed.\n\nEach task due_by and \
                       deadline inside the window is listed too, under `task_dates`: the calendar \
                       draws them as events, so a question about what is coming up needs them. The \
                       event categories configured in `.mory/calendars.yaml` are listed under \
                       `categories`, as declared, and the config's `alarms`, saying when events \
                       and task dates ring where a note does not. Events subscribed from an \
                       external calendar are a separate tool, list_imported_events.\n\nThis is the \
                       declarations, for editing them. To ask what is on, use list_agenda.\
                       \n\nEach event also gives the `version` of its note it was listed at, which \
                       a change of it made of what this list showed passes to update_event or \
                       remove_event, as one made of read_note passes that version: they then \
                       refuse a change where the event has changed since. An event keyed by a \
                       number or a boolean is named by the key's text, and one of an `events` \
                       written as a list by its place in it, as the calendar names them; the \
                       event tools refuse those, saying how to make the key text.",
        annotations(title = "List events", read_only_hint = true, open_world_hint = false)
    )]
    pub async fn list_events(
        &self,
        Parameters(args): Parameters<tools::EventsArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        tools::list_events(&self.state, args).await
    }

    #[tool(
        name = "list_imported_events",
        description = "List the events from the external calendars subscribed in \
                       `.mory/calendars.yaml`, expanded over a window of whole days and a day \
                       either side of it in UTC: each feed keeps its own zone, so the window is \
                       widened rather than cut in one, and events from just outside the days \
                       asked for may be listed too. Each time carries the offset of the zone its \
                       feed gives it. Check a `start` against the days meant.\n\nThese \
                       are a live view of someone else's calendar: they are read-only, they are \
                       not stored in the repository, and they must never be written into it. A \
                       calendar that could not be read is reported in `calendars` with its \
                       error rather than failing the call. A calendar's `description`, where the \
                       user wrote one, says what it holds: whose events they are, and which of \
                       them are the user's own.\n\nAn event the user has converted \
                       into a note under `.events/` is still listed here. The note, which \
                       list_events returns, names the original in its `ical` (`uid`, and \
                       `recurrence_id` for one occurrence), and the calendar draws only the \
                       note, so count such an event once.\n\nEach occurrence is listed on its \
                       own. The whole definition of the series it belongs to is returned under \
                       `series`, keyed by `uid`, only with `include_series`.\n\nTo ask what is \
                       on, use list_agenda, which keeps to the days asked for in one zone, \
                       expands the notes too and leaves out what a note claims.",
        annotations(title = "List imported events", read_only_hint = true, open_world_hint = true)
    )]
    pub async fn list_imported_events(
        &self,
        Parameters(args): Parameters<tools::ImportedEventsArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        tools::list_imported_events(&self.state, args).await
    }

    #[tool(
        name = "create_note",
        description = "Create a new note and commit it. Requires the notes:write scope.\n\nOmit \
                       `path` and it becomes `<uuid>.md` at the repository root, which is what \
                       the web app does. A path under `.tasks/` is refused: a note there is a \
                       task, which create_task makes, checking what it holds. Fails rather than \
                       overwriting an existing file. \
                       The result gives the note's `version`, for update_note to name.\
                       \n\nLeave `created_at` out of a Markdown note's frontmatter: moried \
                       writes it, as the time the note is made, and refuses a new note that \
                       carries one, since no value sent with a note is when it was made. The \
                       result then gives the note as written, under `content`. A note whose \
                       frontmatter does not read as a YAML mapping is refused, as is one whose \
                       fences are not lines that are exactly `---`. So is a \
                       `.mory/calendars.yaml` holding a value moried or the web app would leave \
                       out, as update_note says.",
        annotations(title = "Create a note", read_only_hint = false, destructive_hint = false,
                    idempotent_hint = false, open_world_hint = false)
    )]
    pub async fn create_note(
        &self,
        Parameters(args): Parameters<tools::CreateNoteArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        tools::create_note(&self.state, args).await
    }

    #[tool(
        name = "update_note",
        description = "Replace a note's entire content and commit it. Requires the notes:write \
                       scope.\n\nThis is not a patch: read_note first and send the whole file \
                       back, frontmatter included, or everything you did not send is lost. \
                       Send with it the `version` read_note gave: a note that has changed \
                       since, in the web app or by another tool, is not replaced, and the call \
                       says to read it again. The result gives the version the note now has, \
                       for the next call to name without reading it back. A \
                       file read_note does not return whole -- one longer than it returns, an \
                       image, or text not in UTF-8 -- is refused, since it cannot have been \
                       read whole. A note's `created_at` is not changed: send it as read_note \
                       gave it, or leave it out and it is put back, the result then giving the \
                       note as written under `content`. Another value is refused, as is one \
                       for a note that has none. `.mory/calendars.yaml` is refused while it \
                       holds a value moried or the web app would leave out -- a subscription \
                       without a text `id` and `url`, an `enabled` other than true or false, an \
                       alarm outside the grammar, a key neither reads -- and the refusal names \
                       each.\
                       \n\nTo change a task or an event, use the task and event tools instead: \
                       they edit its frontmatter in place, in one step, and check what they \
                       write, where this checks only that the frontmatter it is sent reads as a \
                       YAML mapping between fences that are lines exactly `---`. Those tools \
                       refuse a note whose fences are not, so this is the tool that fixes one.",
        annotations(title = "Update a note", read_only_hint = false, destructive_hint = true,
                    idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn update_note(
        &self,
        Parameters(args): Parameters<tools::UpdateNoteArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        tools::update_note(&self.state, args).await
    }

    #[tool(
        name = "rename_note",
        description = "Give a file another name where it stands, and commit it. Requires the \
                       notes:write scope.\n\nThe file stays in its directory: give its new name \
                       alone, with its extension (`scheme.md`), and use move_note or move_task \
                       to put it elsewhere. A note's children, the files in the directory named \
                       as it is without its extension, are renamed with it in the same commit \
                       (`plan/` becomes `scheme/`), so they stay under it. A task keeps the \
                       UUIDv4 its file name ends with, since the day plans name it by that UUID \
                       and its subtasks live in the directory it names: renaming one means \
                       changing only the readable prefix in front of it; a file in `.tasks/` \
                       named outside the convention is renamed into it to mend it. Fails rather \
                       than overwriting an existing file or directory, and refuses to give \
                       `.mory/calendars.yaml` a file update_note would refuse to write there. A \
                       table's note takes the CSV files of its rows along, and the tables naming \
                       what was renamed go on naming it; other links to it are not rewritten.",
        annotations(title = "Rename a note", read_only_hint = false, destructive_hint = false,
                    idempotent_hint = false, open_world_hint = false)
    )]
    pub async fn rename_note(
        &self,
        Parameters(args): Parameters<tools::RenameNoteArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        tools::rename_note(&self.state, args).await
    }

    #[tool(
        name = "move_note",
        description = "Move a note under another note, into a folder, or to the top level, \
                       keeping its file name, and commit it. Requires the notes:write \
                       scope.\n\nA note's place in the note tree is its path, so this renames \
                       the note into the directory its new parent covers (`plan.md` under \
                       `ideas.md` becomes `ideas/plan.md`), or into the folder named \
                       (`archive/2026`, which need not exist yet), and every file in the \
                       directory the note itself covers with it, in one commit: the web app's \
                       Move. This is how a note changes where it is; rename_note changes only \
                       its name. Refuses a file the note tree leaves out, which is any whose \
                       path has a part beginning with a dot -- under `.tasks/`, `.events/` or \
                       `.mory/`, say -- a folder named so or holding a backslash, a move under the \
                       note itself, and one that meets a file or a directory already there; \
                       nothing is renamed then. A table's note takes the CSV files of its rows \
                       along, and the tables naming what was moved go on naming it; other links \
                       to it are not rewritten.",
        annotations(title = "Move a note in the note tree", read_only_hint = false,
                    destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    pub async fn move_note(
        &self,
        Parameters(args): Parameters<tools::MoveNoteArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        tools::move_note(&self.state, args).await
    }

    #[tool(
        name = "move_task",
        description = "Move a task under another task, or to the top of the task tree, keeping \
                       its file name, and commit it. Requires the notes:write scope.\n\nA \
                       task's subtasks live in the directory beside its file named by its bare \
                       UUID, so this renames the task into its new parent's directory \
                       (`.tasks/<uuid>.md` under `.tasks/<parent-uuid>.md` becomes \
                       `.tasks/<parent-uuid>/<uuid>.md`) and every file in its own directory \
                       with it, in one commit: what dragging a task in the web app's tree does. \
                       Name the task and its new parent by their paths, as list_tasks gives \
                       them. The task keeps its UUID, so the day plans still name it. Refuses a \
                       move under the task itself or one of its subtasks, and one that meets a \
                       file or a directory already there; nothing is renamed then.",
        annotations(title = "Move a task in the task tree", read_only_hint = false,
                    destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    pub async fn move_task(
        &self,
        Parameters(args): Parameters<tools::MoveTaskArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        tools::move_task(&self.state, args).await
    }

    #[tool(
        name = "upload_file",
        description = "Put a file that is not a note in the repository -- an image, a PDF, a \
                       data file -- and commit it. Requires the notes:write scope.\n\nThe \
                       content is the file's bytes in base64, so this is for a file you hold \
                       the exact bytes of and that is small: at most 1024 KiB, and in practice \
                       whatever you can write out without error, a few tens of KiB. Never \
                       reconstruct or guess at bytes: a PNG, JPEG, GIF, WebP or PDF that is not \
                       whole is refused, and any other kind is stored as sent. For anything \
                       larger, ask the user to upload it in the web app.\n\nThe file is \
                       written only where there is none: a path already taken is refused, \
                       rather than replaced, and sending the same bytes again changes nothing. \
                       Notes are written with create_note, and nothing is uploaded under \
                       `.tasks/`, `.events/` or `.mory/`. The answer gives the `link` a note \
                       names the file by: `![Plot](/figures/plot.png)` shows an image, \
                       `[Paper](/papers/x.pdf)` links a file.",
        annotations(title = "Upload a file", read_only_hint = false, destructive_hint = false,
                    idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn upload_file(
        &self,
        Parameters(args): Parameters<tools::UploadFileArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        tools::upload_file(&self.state, args).await
    }

    #[tool(
        name = "delete_note",
        description = "Delete a note and commit the deletion. Requires the notes:write \
                       scope.\n\nThe content stays in the Git history, so this is recoverable, \
                       but the note leaves the app. Ask before deleting anything you were not \
                       explicitly told to delete. If you read the note, pass the `version` \
                       read_note gave: a note changed since, in the web app or by another tool, \
                       is then left rather than deleted with a change nobody has seen.\n\nDo \
                       not delete a task with this: use \
                       delete_task, which refuses one that still has subtasks. This deletes the \
                       file whatever is under it, which would leave a task's subtasks at the top \
                       of the tree with nothing to say what they were part of. It is for \
                       ordinary notes, and for a file under `.tasks/` named outside the \
                       convention, which is in no tree and which delete_task does not take.",
        annotations(title = "Delete a note", read_only_hint = false, destructive_hint = true,
                    idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn delete_note(
        &self,
        Parameters(args): Parameters<tools::DeleteNoteArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        tools::delete_note(&self.state, args).await
    }

    #[tool(
        name = "delete_task",
        description = "Delete a task and commit the deletion. Requires the notes:write \
                       scope.\n\nThis is how a task is deleted, as the web app deletes one. A \
                       task that still has subtasks, or any other file in the directory named \
                       by its UUID, is refused: delete each first, or move it elsewhere -- a \
                       subtask with delete_task or move_task, any other file with delete_note, \
                       as neither task tool takes a file that is no task. The day plans that name it are left as they are, as the \
                       record of what was planned, and list_plan reports the task as unknown \
                       from then on. A task that is over is usually better completed or \
                       cancelled, with complete_task or cancel_task, than deleted: it then \
                       stays as a record. The content stays in the Git history, so this is \
                       recoverable, but the task leaves the app. Ask before deleting anything \
                       you were not explicitly told to delete. If you read the task, pass the \
                       `version` read_note gave: a task changed since is then left rather than \
                       deleted with a change nobody has seen.",
        annotations(title = "Delete a task", read_only_hint = false, destructive_hint = true,
                    idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn delete_task(
        &self,
        Parameters(args): Parameters<task_tools::DeleteTaskArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        task_tools::delete_task(&self.state, args).await
    }

    #[tool(
        name = "create_task",
        description = "Create a task and commit it. Requires the notes:write scope.\n\nA task \
                       is an ordinary note under `.tasks/` carrying a `task:` block. It needs \
                       a title that is not blank, and a status, which defaults to backlog. \
                       importance is low, \
                       medium or high, or left out for an unrated task. lead_time is how long \
                       the work needs before its date, in whole days or weeks (`14d`, `2w`); \
                       left out, it is the longest `.mory/tasks.yaml` sets for one of its tags, \
                       else that file's default, else 7d. estimate is how long the work itself \
                       takes, in hours and minutes (`3h`, `90m`, `1h 30m`), which the web app \
                       fills a planned day with. available_from is \
                       when it can be started, due_by the soft target and deadline the hard \
                       cutoff, and due_by_alarms and deadline_alarms say when those two ring. A \
                       status that carries more -- what is waited for and until when, why it is \
                       on hold, when it was done -- takes it here as update_task does.\n\nThis \
                       is how a task is made: create_note checks none of this.\n\nUrgency and \
                       progress are worked out from these and cannot be \
                       set. To put it on a day's plan, use plan_task. The result echoes the \
                       whole file back so the defaults are visible, with its `version` for the \
                       first change of it to name.",
        annotations(title = "Create a task", read_only_hint = false, destructive_hint = false,
                    idempotent_hint = false, open_world_hint = false)
    )]
    pub async fn create_task(
        &self,
        Parameters(args): Parameters<task_tools::CreateTaskArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        task_tools::create_task(&self.state, args).await
    }

    #[tool(
        name = "update_task",
        description = "Change a task's title, body, tags, status, importance, lead_time or \
                       estimate, each in place. Requires the notes:write scope.\n\nOnly what is \
                       given changes, and the rest of the note is untouched, comments and \
                       hand-formatting included: this, with set_task_dates for its dates and \
                       alarms, changes everything the web app's task editor does, so a task \
                       needs no update_note. It needs the `version` read_note or list_tasks \
                       gave for the task, as the web app names the version it read or drew with \
                       every change: what \
                       this call sets is refused where it changed since, and a change since to \
                       anything else is kept. title replaces the note's first `#` heading; body \
                       replaces everything under it, whole, so read the note first, and a body \
                       is refused where the text under the title changed since, or where the \
                       note is longer than read_note returns; tags replaces the list. Changing \
                       status replaces the whole status block, so the keys the new one requires \
                       must come with it: `waiting` needs waiting_for, `blocked` needs \
                       blocked_by, `on_hold` needs hold_reason, `canceled` needs cancel_reason, \
                       and none of them may be blank, as the web app's task editor will not \
                       save one. \
                       `done` and `canceled` default their timestamp to now. Setting the status \
                       a task already has changes only the keys given and keeps the rest; to \
                       take an optional one off -- contact, expected_by, follow_up_at, \
                       review_at, completion_note -- give it empty. The result gives the \
                       `version` the task now has, for the next change of it to name.",
        annotations(title = "Update a task", read_only_hint = false, destructive_hint = true,
                    idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn update_task(
        &self,
        Parameters(args): Parameters<task_tools::UpdateTaskArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        task_tools::update_task(&self.state, args).await
    }

    #[tool(
        name = "complete_task",
        description = "Mark a task done and commit it. Requires the notes:write scope.\n\nSets \
                       the status to done with a completed_at of now unless one is given. A \
                       task already done keeps its completed_at and completion_note unless new \
                       ones are given, so completing it again with nothing new is refused, and \
                       nothing is committed. A parent's progress follows from it. It needs the \
                       `version` read_note or list_tasks gave for the task: one whose status \
                       changed since is left as it is, and the change refused. The result \
                       gives the `version` the task now has.",
        annotations(title = "Complete a task", read_only_hint = false, destructive_hint = false,
                    idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn complete_task(
        &self,
        Parameters(args): Parameters<task_tools::CompleteTaskArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        task_tools::complete_task(&self.state, args).await
    }

    #[tool(
        name = "cancel_task",
        description = "Cancel a task and commit it. Requires the notes:write scope.\n\nThe \
                       schema requires a reason, which is the point: a cancelled task with no \
                       reason is indistinguishable later from one that was forgotten. It needs \
                       the `version` read_note or list_tasks gave for the task: one whose status \
                       changed since is left as it is, and the change refused. The result \
                       gives the `version` the task now has.",
        annotations(title = "Cancel a task", read_only_hint = false, destructive_hint = false,
                    idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn cancel_task(
        &self,
        Parameters(args): Parameters<task_tools::CancelTaskArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        task_tools::cancel_task(&self.state, args).await
    }

    #[tool(
        name = "set_task_dates",
        description = "Set or clear a task's available_from, due_by and deadline, and when the \
                       last two ring. Requires the notes:write scope.\n\nThe dates say when the \
                       task can start and when it is due; which day it is worked on is a day \
                       plan's, set with plan_task. They are bare dates (`2026-03-15`) \
                       or datetimes carrying their offset (`2026-03-15 09:00:00+09:00`), with \
                       no fraction of a second: the calendar draws no such date. due_by \
                       and deadline are drawn on the calendar in their own colours, so they are \
                       events as well as fields: list_agenda lists them with the rest of what is \
                       on, and list_events under `task_dates`. \
                       `due_by_alarms` and `deadline_alarms` say when each rings, as offsets \
                       (`-1h`) or times on its day (`09:00`, `-1d 18:00`). It needs the \
                       `version` read_note or list_tasks gave for the task: one where a date this \
                       call sets or clears changed since, or any of its alarms where the call \
                       sets or clears some, is left as it is, and the change refused. The \
                       result gives the `version` the task now has.",
        annotations(title = "Set a task's dates", read_only_hint = false,
                    destructive_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn set_task_dates(
        &self,
        Parameters(args): Parameters<task_tools::SetTaskDatesArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        task_tools::set_task_dates(&self.state, args).await
    }

    #[tool(
        name = "add_event",
        description = "Add a calendar event to a note's `events:` frontmatter and commit it. \
                       Requires the notes:write scope.\n\nThe note must exist already; for an \
                       event with a note of its own, make one under `.events/` with create_note \
                       first. An event is keyed by its name in that \
                       map, so the name must not already be taken. It needs a `start`, or a \
                       list of occurrences in `add_instances`, each with its own `start`, for \
                       one that happens on dates no rule describes. A bare date makes an \
                       all-day occurrence, a datetime carrying its offset a timed one, and the \
                       shape is the only thing that says which. `end` may be a datetime, a bare \
                       time of day, or a duration such as `+1.5h`.\n\nIn \
                       a `repeat` rule, weekdays are three letters (`wed`), not iCal's two, and \
                       may carry an ordinal: `3wed` is the third Wednesday, which needs `freq: \
                       monthly` or `yearly`. `tz` is an IANA zone name such as `Asia/Tokyo`, \
                       never an offset. A rule recurs from the event's `start`, so it needs one, \
                       and `exclusions` take occurrences out of a rule, so they need a \
                       `repeat`. A rule the calendar would expand nothing of is refused: an \
                       ordinal past what its period counts (`-6fri`), `bymonthday` under \
                       `freq: weekly`, months that have none of its days, or an `until` before \
                       the `start`.\n\n`category` names an event category configured in \
                       `.mory/calendars.yaml`, which list_events lists; one that is not \
                       configured is refused rather than invented.\n\n`alarms` says when it \
                       rings, as offsets from the start (`-10m`, `+1h`) or times on its day \
                       (`09:00`, `-1d 18:00`); the sign is required, and `[]` silences it.\
                       \n\nIt needs the `version` read_note or list_events gave for the note: an \
                       event of that name made or taken away since is left as it is, and the \
                       change refused. \
                       The result gives the `version` the note now has.",
        annotations(title = "Add an event", read_only_hint = false, destructive_hint = false,
                    idempotent_hint = false, open_world_hint = false)
    )]
    pub async fn add_event(
        &self,
        Parameters(args): Parameters<event_tools::EventArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        event_tools::add_event(&self.state, args).await
    }

    #[tool(
        name = "update_event",
        description = "Change a calendar event already declared in a note's `events:` \
                       frontmatter. Requires the notes:write scope.\n\nOnly the fields given \
                       are changed; name keys in `clear` to remove them. The rest of the note, \
                       comments and hand-formatting included, is untouched. The same spelling \
                       rules as add_event apply: three-letter weekdays with an optional \
                       ordinal, a rule the calendar can expand, an IANA zone name for `tz`, \
                       offsets on datetimes and none on dates, a `category` that is already \
                       configured, and `alarms` as offsets \
                       or times on the day, with `clear: [\"alarms\"]` to go back to the \
                       category's and the config's.\n\nMany events list their occurrences one \
                       by one, under `instances` or the older `times`, rather than by a rule. \
                       To add one or take one out, use `add_instances` and `remove_instances`, \
                       not `start`, which is the event's own occurrence apart from that list. \
                       An occurrence to remove is named by its `start`, matched by instant, \
                       and every occurrence listed at that moment goes. Removing one and adding \
                       another in the same call replaces it in one commit; the new one has only \
                       the fields `add_instances` gives it, so repeat any of the old one's to \
                       keep them. The other occurrences are left as the note wrote them.\
                       \n\nA rule's `overrides`, which change one occurrence it generates, can \
                       be cleared here but not written. To move or change one occurrence of a \
                       rule, exclude it -- `exclusions` is set whole, so send those it has too \
                       -- and list what replaces it with `add_instances`, or write an override \
                       with read_note and update_note.\n\nIt needs the `version` read_note or \
                       list_events gave for the note, as the web app's editor names the version \
                       it read with \
                       every save: an event that changed since in any of its keys is left as it \
                       is, and the change refused, while a change since to the rest of the note \
                       is kept. The result gives the `version` the note now has.",
        annotations(title = "Update an event", read_only_hint = false, destructive_hint = true,
                    idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn update_event(
        &self,
        Parameters(args): Parameters<event_tools::EventArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        event_tools::update_event(&self.state, args).await
    }

    #[tool(
        name = "remove_event",
        description = "Remove one event from a note's `events:` frontmatter and commit it. \
                       Requires the notes:write scope.\n\nThe note itself stays; only that \
                       entry in the map goes. Events from a subscribed external calendar are \
                       not in any note and cannot be removed this way. It needs the `version` \
                       read_note or list_events gave for the note: an event that changed since \
                       is left as it \
                       is, and the removal refused. The result gives the `version` the note now \
                       has.",
        annotations(title = "Remove an event", read_only_hint = false, destructive_hint = true,
                    idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn remove_event(
        &self,
        Parameters(args): Parameters<event_tools::RemoveEventArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        event_tools::remove_event(&self.state, args).await
    }

    #[tool(
        name = "read_note",
        description = "Read one note's Markdown source, YAML frontmatter included, by the \
                       exact repository path a search result reported.\n\n`version` names \
                       what was read, for update_note to replace that and nothing newer, and for \
                       the task and event tools to check what they change. A file over 256 KiB \
                       is cut there, at a character boundary, and `truncated_at_bytes` says how \
                       much was returned; search_notes in `grep` mode still finds text in the \
                       rest. One cut so still gives its version, for the task and event tools, \
                       which change only what they are given; update_note does not replace it.",
        annotations(title = "Read a note", read_only_hint = true, open_world_hint = false)
    )]
    pub async fn read_note(
        &self,
        Parameters(args): Parameters<tools::ReadArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        tools::read_note(&self.state, args).await
    }

    #[tool(
        name = "list_tables",
        description = "List the tables: structured records such as purchases or shipments, each a \
                       CSV file of rows beside a Markdown note of the same name whose `table:` \
                       frontmatter names its columns and their types. Gives each note's path, how \
                       many rows it has and its columns; read_table reads one.",
        annotations(title = "List tables", read_only_hint = true, open_world_hint = false)
    )]
    pub async fn list_tables(
        &self,
    ) -> Result<CallToolResult, ErrorData> {
        table_tools::list_tables(&self.state).await
    }

    #[tool(
        name = "read_table",
        description = "Read rows of a table with its columns and its version. Give the path of \
                       its note or its CSV file; a large table goes on in `item.2.csv` and so on, \
                       given as `files`, and is still the one table `item.csv` names. The last \
                       rows are given, which are mostly the \
                       latest, 50 unless `limit` says otherwise; `where` and `containing` narrow \
                       them, and `offset` goes further back. Each row has its number, which the \
                       tools that change a row take together with the `version`, and the cells \
                       that hold something. A column of the type relation names a row of the \
                       table `to` by that table's key, one of the type note or image a file by its \
                       path, as add_table_rows takes one, and one with a `formula` is worked \
                       out and written nowhere. `group` and `sum` add columns up, by day say, rather than \
                       leave the sums to be made from the rows, and `view` narrows, \
                       groups and adds up as one of the table's `views` says, with the rows still \
                       in the order recorded and every column given. `actions` and `row_actions` are the ways its reader \
                       begins a new row, which run_table_action takes. `problems` names cells \
                       holding what their column does not take. The note itself, which may say how the columns are \
                       meant, is read with read_note.",
        annotations(title = "Read a table", read_only_hint = true, open_world_hint = false)
    )]
    pub async fn read_table(
        &self,
        Parameters(args): Parameters<table_tools::ReadArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        table_tools::read_table(&self.state, args).await
    }

    #[tool(
        name = "add_table_rows",
        description = "Add rows after the last of a table, in one commit or none. Requires the \
                       notes:write scope. Each row is its values by column name. A column left \
                       out takes its default, which may be today's date; one given an empty text \
                       is left empty. Dates are bare (`2026-03-15`), datetimes carry their offset \
                       (`2026-03-15 09:00:00+09:00`), a choice is one of its options, several \
                       choices are a list, a relation is the key of a row that is already in the \
                       table it names, and a note or an image is the path of a file that is there, \
                       which create_note or upload_file puts there first: from the root after a \
                       leading slash, from the table's note without one, and as the file is named, \
                       a space as a space and not as `%20`. A value its column does not take is refused, naming \
                       why, and nothing is added. To make a table, make its note with \
                       create_note, with a `table:` block: `table: { fields: { day: date, slot: \
                       [am, pm], weight: { type: number, unit: kg }, item: { type: relation, to: \
                       item.csv } } }`; the first row makes the CSV file, over the version \
                       `absent`. A table others name rows of says which column by `key:`. A \
                       field may be a formula, `gross: =weight * boxes`, `cost: =item.price * \
                       amount` by way of a relation, or `spent: =sum(\"purchases.csv\", cost)` of \
                       the rows of another table that name this one (sum, count, min, max, average); \
                       a name with a space or a sign in it goes between backquotes.",
        // Not idempotent: a column whose default is `=now` makes another row of the same call.
        annotations(title = "Add rows to a table", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    pub async fn add_table_rows(
        &self,
        Parameters(args): Parameters<table_tools::AddArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        table_tools::add_rows(&self.state, args).await
    }

    #[tool(
        name = "update_table_rows",
        description = "Change cells of a table's rows, in one commit or none, leaving every other \
                       cell as it is. Requires the notes:write scope. Rows are named by their \
                       number in the `version` read_table gave; one changed or deleted since is \
                       refused, so read the table again. Values are written as add_table_rows \
                       takes them. A key changed is changed in every table that names the row by \
                       it too, which `also_changed` lists.",
        annotations(title = "Change rows of a table", read_only_hint = false, destructive_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn update_table_rows(
        &self,
        Parameters(args): Parameters<table_tools::UpdateArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        table_tools::update_rows(&self.state, args).await
    }

    #[tool(
        name = "delete_table_rows",
        description = "Delete rows of a table, in one commit or none. Requires the notes:write \
                       scope. Rows are named by their number in the `version` read_table gave; \
                       one changed since is refused, as is one that rows of another table name by \
                       its key.",
        annotations(title = "Delete rows of a table", read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    pub async fn delete_table_rows(
        &self,
        Parameters(args): Parameters<table_tools::DeleteArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        table_tools::delete_rows(&self.state, args).await
    }

    #[tool(
        name = "run_table_action",
        description = "Add the row that an action of a table begins, in one commit. Requires the \
                       notes:write scope. read_table lists the `actions`, taken of no row, and the \
                       `row_actions`, taken of the row numbered `row`, such as the next load for a \
                       depot. Either begins the new row with the default of each column, as \
                       add_table_rows does, but for those under `set`, which take what is given \
                       there: a `text`, or as `from` a column whose cell of row `row` it is. One \
                       with `into` adds the row to that table, and asks for its version as \
                       `into_version`: a call made again with the same one, as after an answer \
                       that was lost, adds the row once. \
                       `values` go before all of these: give those of the columns under `edit`, \
                       which are the ones to be gone over each time. Nothing is added where the \
                       table changed since `version`.",
        annotations(title = "Run a table's action", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    pub async fn run_table_action(
        &self,
        Parameters(args): Parameters<table_tools::ActionArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        table_tools::act(&self.state, args).await
    }

    #[tool(
        name = "add_table_row_note",
        description = "Make a note for one row of a table and name it in a column of the type \
                       `note`, in one commit. Requires the notes:write scope. The note is made \
                       under the table's own, named by the row's key, and holds only that as its \
                       title: write in it with update_note. For a row that needs more said of it \
                       than its cells hold.",
        annotations(title = "Add a note to a row", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    pub async fn add_table_row_note(
        &self,
        Parameters(args): Parameters<table_tools::NoteArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        table_tools::add_note(&self.state, args).await
    }

    #[tool(
        name = "list_plan",
        description = "Read the day plans between two dates, both included.\n\nA day plan is \
                       the ordered list of tasks to work on that day. Each entry names its task \
                       by the UUIDv4 its file name ends with, and carries its `result` once one \
                       is recorded: `worked`, meaning effort went into it that day rather than that it is \
                       done, or `missed`. collect_undone, the web app's Collect undone, marks \
                       each open task's unrecorded entry on a past day missed and plans it \
                       again for today.\n\n\
                       `tasks` gives the path, title and status of each task the window's \
                       plans name, keyed by its UUID; a note without a title, or a task that \
                       names no status, leaves that field out. A UUID that names no task, or a \
                       month's file that cannot be read, is reported in `warnings` rather than \
                       failing the call.",
        annotations(title = "List day plans", read_only_hint = true, open_world_hint = false)
    )]
    pub async fn list_plan(
        &self,
        Parameters(args): Parameters<plan_tools::ListArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        plan_tools::list_plan(&self.state, args).await
    }

    #[tool(
        name = "plan_task",
        description = "Add a task to a day's plan and commit it. Requires the notes:write \
                       scope.\n\nThe task goes to `position` on the day's list, or to its end, \
                       and a task already on it stays where it is: a day lists a task once, and \
                       move_planned_task is what moves one. A `result` is recorded on the \
                       entry, on one already there too, whose place is kept: `worked` logs work \
                       done on the day in one call, whether or not the task was planned there. \
                       Without one, the entry is left unrecorded, or as it was. A call that \
                       would leave the plan as it was is refused, and nothing is committed.\n\nA UUID that names no task \
                       is planned all the same, and the result says so with `unknown_task`.",
        annotations(title = "Plan a task", read_only_hint = false, destructive_hint = true,
                    idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn plan_task(
        &self,
        Parameters(args): Parameters<plan_tools::PlanArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        plan_tools::plan_task(&self.state, args).await
    }

    #[tool(
        name = "record_plan_result",
        description = "Record how a task on a day's plan went, and commit it. Requires the \
                       notes:write scope.\n\n`worked` says effort went into it that day, not \
                       that it is done: complete_task says that. `missed` says it was planned \
                       and not worked on. Omit `result` \
                       to make the entry unrecorded again. The task must already be on that \
                       day's plan, and a result it already has is refused rather than \
                       committed again.",
        annotations(title = "Record a plan result", read_only_hint = false,
                    destructive_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn record_plan_result(
        &self,
        Parameters(args): Parameters<plan_tools::ResultArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        plan_tools::record_result(&self.state, args).await
    }

    #[tool(
        name = "unplan_task",
        description = "Take a task off one day's plan and commit it. Requires the notes:write \
                       scope.\n\nThe entry goes with its result, so a record of work done is \
                       lost from the plan; the task itself, and the rest of the day, are \
                       untouched. A UUID that names no task can be taken off too; one the day \
                       does not list is refused.",
        annotations(title = "Remove a plan entry", read_only_hint = false,
                    destructive_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn unplan_task(
        &self,
        Parameters(args): Parameters<plan_tools::UnplanArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        plan_tools::unplan_task(&self.state, args).await
    }

    #[tool(
        name = "move_planned_task",
        description = "Move a task's entry on a day's plan to another place on that day, or to \
                       another day, and commit it. Requires the notes:write scope.\n\nThe entry \
                       moves as it is, its result with it. `position` counts from 0 \
                       among the destination's other entries, and omitted puts it last; to \
                       reorder a day, give the same day as `from` and `to`. The task must be on \
                       `from`'s plan and, when the days differ, not yet on `to`'s. A move \
                       between two months is one commit all the same, and one that would leave \
                       the plans as they were is refused.",
        annotations(title = "Move a plan entry", read_only_hint = false, destructive_hint = false,
                    idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn move_planned_task(
        &self,
        Parameters(args): Parameters<plan_tools::MoveArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        plan_tools::move_planned_task(&self.state, args).await
    }

    #[tool(
        name = "collect_undone",
        description = "Bring forward what was planned and not done, and commit it: the web \
                       app's Collect undone. Requires the notes:write scope.\n\nEvery entry on \
                       a day before `today` that has no result, and whose task is neither done \
                       nor canceled, is marked `missed`, and each such task is put on `today`'s \
                       plan once, after what is there. An entry with a result is left alone, so \
                       a task worked on and not finished is not brought forward: plan it again \
                       with plan_task. An entry naming no task is left alone too. A past month \
                       whose file cannot be read is passed over and named in `left_out`, or in \
                       the refusal when nothing else is left undone; today's must read. With \
                       nothing left undone, nothing is committed.",
        annotations(title = "Collect undone tasks", read_only_hint = false,
                    destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn collect_undone(
        &self,
        Parameters(args): Parameters<plan_tools::CollectArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        if !granted(&context, SCOPE_WRITE) {
            return Ok(needs_write_scope());
        }
        plan_tools::collect_undone(&self.state, args).await
    }
}

// Naming the field is not cosmetic: left to its default the handler calls `Self::tool_router()`
// and rebuilds the whole router on every request.
#[tool_handler(router = self.tool_router)]
impl ServerHandler for Mory {
    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, ErrorData> {
        if let Some(message) = obsolete_task_arguments(&request.name, request.arguments.as_ref()) {
            return Ok(tool_error(message).into());
        }
        let call = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        self.tool_router.call(call).await
    }

    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new("mory", env!("CARGO_PKG_VERSION"))
                    .with_title("mory notes")
                    .with_description(
                        "One person's notes, stored as Markdown files in a Git repository.",
                    ),
            )
            .with_instructions(INSTRUCTIONS)
    }
}

/// What a model needs to know about this repository before its first call.
///
/// Written for the model rather than the user: the things it would otherwise have to discover by
/// trial and error, and the places where guessing produces a file the user has to repair by hand.
const INSTRUCTIONS: &str = "\
mory is one person's notes, stored as Markdown files in a Git repository. Every write is a \
commit. Most write tools take its message, so say in it what you changed; the plan tools write \
their own.

Structure comes from the paths, not from a database:
- `.tasks/` holds tasks, `.events/` holds calendar entries, `.mory/` holds configuration and, \
under `.mory/plans/`, the day plans.
- Anything else is an ordinary note, named freely. Its children are the notes in the directory \
named as it is without `.md`: `ideas.md` is the parent of `ideas/draft.md`. To put a note \
under another, in a folder, or back at the top level, use move_note, which takes the notes under \
it along; rename_note changes only its name, where it stands.
- Under `.tasks/` the naming is strict, because the task tree is derived from it: a file name \
ends with a UUIDv4, optionally after a readable prefix (`report-<uuid>.md`), and a subtask lives \
in a directory named by its parent's bare UUID (`.tasks/<uuid>/`). A task named any other way is \
not in the task tree. To put a task under another, or back at the top, use move_task, which \
takes its subtasks along.
- A note links another file, or shows an image, by its path, as GitHub reads one: from the \
repository's root after a leading slash (`[Draft](/ideas/draft.md)`, `![Plot](/plot.png)`), and \
from the note's own directory without one. Never write the web app's address for a file \
(`/note/...`, `/api/files/...` or a URL), which depends on where it is served.

Tasks and calendar entries are YAML frontmatter on an ordinary note -- a `task:` block or an \
`events:` map -- never separate records. Change them with the task tools (create_task, \
update_task, complete_task, cancel_task, set_task_dates, move_task, delete_task) and the event tools (add_event, \
update_event, remove_event): they check what they write and change only the keys they are \
given, leaving the rest of the note as it was. Between them the task tools change everything \
about a task -- its title, body and tags too -- so a task is made, changed and deleted with them \
alone: create_note refuses a path under `.tasks/`, and delete_note would leave a task's subtasks \
behind. update_note rewrites the whole file without those checks, so keep it for what those \
tools cannot do, such as mending a note one of them refuses to edit. Day plans are the one exception: \
which tasks are worked on which day is kept apart from the tasks, in one file a month, and \
changed with the plan tools rather than update_note.

Records kept as rows -- purchases, shipments, anything logged again and again -- are tables: a CSV \
file beside a note of the same name, whose `table:` frontmatter says what its columns hold. A large \
one goes on in further files, `item.2.csv` after `item.csv`, and is still one table. Read \
and change them with the table tools (list_tables, read_table, add_table_rows, update_table_rows, \
delete_table_rows, run_table_action, add_table_row_note), which check each value against its column.

Two things are easy to get wrong and expensive to fix:
- Datetimes carry their UTC offset (2025-04-10 09:00:00+09:00), to the second at most; plain \
dates are bare (2025-04-10). The one exception is `repeat.tz`, which is an IANA zone name. Older notes may \
write a time without an offset (2025-04-10 09:00): the tools read it in moried's own zone, \
whatever `tz` a call asks for, and list_agenda called without `tz` names that zone in its `tz`. \
Write new ones with the offset.
- Weekdays in a recurrence rule are three letters (`wed`), not iCal's two, and may carry an \
ordinal: `3wed` is the third Wednesday of the month.

Start with search_notes to find a path, then read_note to read it. read_note gives the note's \
`version` with it, which update_note, the task tools and the event tools ask for. list_tasks gives \
each task's and list_events each event's, which the task and the event tools take for a change made \
of what they listed, as they take the one each of them answers with: a note changed since you read \
it is not replaced, nor a task's field changed since that a task tool sets, nor an event changed \
since that an event tool changes, so read it again and make your change to what it holds now. To ask what is on, use \
list_agenda: it lists the notes' events, the subscribed calendars' and the tasks' dates together, \
as the calendar shows them.";

fn obsolete_task_arguments(name: &str, arguments: Option<&serde_json::Map<String, serde_json::Value>>) -> Option<String> {
    if !matches!(name, "create_task" | "update_task" | "set_task_dates") {
        return None;
    }
    let arguments = arguments?;
    let replacements = [
        ("start_at", "start_at was renamed to available_from."),
        ("scheduled_dates", "scheduled_dates was removed; use plan_task(date, task)."),
        ("urgency", "urgency is derived from dates and lead_time; set those instead."),
        ("progress", "progress is derived from descendant statuses; update their status instead."),
    ];
    let messages: Vec<_> = replacements.iter().filter(|(key, _)| arguments.contains_key(*key) || arguments.get("clear").and_then(serde_json::Value::as_array).is_some_and(|keys| keys.iter().any(|value| value.as_str() == Some(*key)))).map(|(_, message)| *message).collect();
    (!messages.is_empty()).then(|| messages.join(" "))
}

#[cfg(test)]
mod result_tests {
    use super::*;

    #[test]
    fn a_result_is_the_same_compact_object_twice() {
        #[derive(Serialize)]
        struct Output {
            path: &'static str,
            items: Vec<u8>,
        }
        let result = json_result(&Output { path: "a.md", items: vec![1, 2] }).unwrap();
        let structured = result.structured_content.clone().expect("structuredContent is set");
        assert_eq!(structured, serde_json::json!({"path": "a.md", "items": [1, 2]}));
        let [block] = result.content.as_slice() else {
            panic!("one text block, not {:?}", result.content);
        };
        let text = &block.as_text().expect("a text block").text;
        assert_eq!(text, r#"{"path":"a.md","items":[1,2]}"#, "compact, in the result's own order");
        assert_eq!(serde_json::from_str::<serde_json::Value>(text).unwrap(), structured);
        assert_eq!(result.is_error, Some(false));
    }

    #[test]
    fn a_result_that_is_not_an_object_is_refused() {
        assert!(json_result(&vec![1, 2]).is_err());
    }
}

#[cfg(test)]
mod argument_tests {
    use super::*;

    /// Whether a property's schema admits `null`: as a type of its own, or as one alternative.
    fn admits_null(schema: &serde_json::Value) -> bool {
        let names_null = |value: &serde_json::Value| match value {
            serde_json::Value::String(name) => name == "null",
            serde_json::Value::Array(names) => names.iter().any(|name| name == "null"),
            _ => false,
        };
        schema.get("type").is_some_and(names_null)
            || ["anyOf", "oneOf"].iter().any(|key| {
                schema.get(*key).and_then(serde_json::Value::as_array).is_some_and(|options| options.iter().any(admits_null))
            })
    }

    // Some clients send `null` for each argument the model left out, as one that writes a tool for
    // OpenAI's strict mode does, which lists every field as required. Taken as left out, it does
    // what leaving the argument out does, rather than fail the call.
    #[test]
    fn every_optional_argument_takes_null() {
        let mut refused = Vec::new();
        for tool in Mory::tool_router().list_all() {
            let schema = serde_json::Value::Object((*tool.input_schema).clone());
            let required: Vec<&str> = schema["required"].as_array().map_or_else(Vec::new, |names| names.iter().filter_map(serde_json::Value::as_str).collect());
            for (name, property) in schema["properties"].as_object().into_iter().flatten() {
                if !required.contains(&name.as_str()) && !admits_null(property) {
                    refused.push(format!("{}.{}", tool.name, name));
                }
            }
        }
        assert_eq!(refused, Vec::<String>::new());
    }

    /// A task changed in part names the version it was made of, as the web app's changes do, so
    /// the schema asks for one as text; a new task, a move and a deletion name none, nor need to.
    /// Left out or sent as null all the same, it reaches the tool, which says what to name, rather
    /// than failing the call as arguments it cannot read.
    #[test]
    fn a_task_change_requires_the_version_it_was_made_of() {
        let mut requiring = Vec::new();
        for tool in Mory::tool_router().list_all() {
            let schema = serde_json::Value::Object((*tool.input_schema).clone());
            if schema["required"].as_array().is_some_and(|names| names.iter().any(|name| name == "version")) {
                assert_eq!(schema["properties"]["version"]["type"], "string", "{}", tool.name);
                requiring.push(tool.name.to_string());
            }
        }
        requiring.sort();
        assert_eq!(requiring, [
            "add_event", "add_table_row_note", "add_table_rows", "cancel_task", "complete_task",
            "delete_table_rows", "remove_event", "run_table_action", "set_task_dates", "update_event", "update_note",
            "update_table_rows", "update_task",
        ]);

        for version in [serde_json::json!({}), serde_json::json!({"version": null})] {
            let mut args = serde_json::json!({"path": "a.md", "message": "m", "cancel_reason": "r"});
            args.as_object_mut().unwrap().extend(version.as_object().unwrap().clone());
            let cancel: crate::mcp::task_tools::CancelTaskArgs = serde_json::from_value(args.clone()).unwrap();
            assert_eq!(cancel.version, None);
            args.as_object_mut().unwrap().remove("cancel_reason");
            let complete: crate::mcp::task_tools::CompleteTaskArgs = serde_json::from_value(args.clone()).unwrap();
            let update: crate::mcp::task_tools::UpdateTaskArgs = serde_json::from_value(args.clone()).unwrap();
            let dates: crate::mcp::task_tools::SetTaskDatesArgs = serde_json::from_value(args).unwrap();
            assert_eq!((complete.version, update.version, dates.version), (None, None, None));

            let mut args = serde_json::json!({"path": "a.md", "name": "Standup", "message": "m"});
            args.as_object_mut().unwrap().extend(version.as_object().unwrap().clone());
            let event: crate::mcp::event_tools::EventArgs = serde_json::from_value(args.clone()).unwrap();
            let removal: crate::mcp::event_tools::RemoveEventArgs = serde_json::from_value(args).unwrap();
            assert_eq!((event.version, removal.version), (None, None));
        }
    }

    #[test]
    fn a_flag_sent_as_null_is_left_unset() {
        let args: crate::mcp::task_tools::UpdateTaskArgs = serde_json::from_value(serde_json::json!({
            "path": "a.md", "message": "m", "clear_importance": null, "clear_lead_time": true,
        })).unwrap();
        assert_eq!((args.clear_importance, args.clear_lead_time), (None, Some(true)));
    }
    // A client asks before a destructive call, so a tool that can replace what a day holds says
    // so: plan_task records a result over the one an entry already has, as record_plan_result
    // does, and unplan_task takes the entry away with its result.
    #[test]
    fn a_tool_that_can_replace_a_recorded_result_is_destructive() {
        for name in ["plan_task", "record_plan_result", "unplan_task"] {
            let tool = Mory::tool_router().list_all().into_iter().find(|tool| tool.name == name).unwrap();
            assert_eq!(tool.annotations.and_then(|hints| hints.destructive_hint), Some(true), "{name}");
        }
    }

    #[test]
    fn obsolete_task_arguments_name_the_replacements() {
        for (key, replacement) in [("start_at", "available_from"), ("scheduled_dates", "plan_task"), ("urgency", "lead_time"), ("progress", "status")] {
            let arguments = serde_json::json!({key: null});
            assert!(obsolete_task_arguments("create_task", arguments.as_object()).unwrap().contains(replacement));
            assert!(obsolete_task_arguments("update_task", arguments.as_object()).unwrap().contains(replacement));
        }
        assert!(obsolete_task_arguments("set_task_dates", serde_json::json!({"clear": ["start_at"]}).as_object()).unwrap().contains("available_from"));
        assert!(obsolete_task_arguments("create_note", serde_json::json!({"start_at": null}).as_object()).is_none());
    }
}

/// The tower service to mount at `{MORIED_ROOT_PATH}v2/mcp`.
pub fn service(
    state: AppState,
    public_url: &str,
) -> StreamableHttpService<Mory, LocalSessionManager> {
    StreamableHttpService::new(
        move || Ok(Mory::new(state.clone())),
        Arc::new(LocalSessionManager::default()),
        transport_config(public_url),
    )
}

/// How the Streamable HTTP transport is configured for this deployment.
///
/// Three settings here are the difference between working and silently refusing everything:
///
/// - `allowed_hosts` defaults to loopback only, as a defence against DNS rebinding attacks on a
///   server running on someone's laptop. Every request from claude.ai is rejected until the
///   public authority is in this list. A reverse proxy that rewrites `Host` to an internal name
///   needs that name here too, which is what `MORIED_MCP_ALLOWED_HOSTS` is for.
/// - `allowed_origins` stays empty, which turns `Origin` validation off: connector traffic is
///   server-side from Anthropic rather than from a browser, so there is no `Origin` to match.
/// - `legacy_session_mode` is turned off, and with it `json_response` takes effect: a tool call
///   becomes one JSON request and one JSON response, with no session to keep. Every tool here
///   reads or writes the repository and holds nothing between calls, so there is no state a
///   session would carry -- and a stateless endpoint survives a restart of this process without
///   the client having to notice.
fn transport_config(public_url: &str) -> StreamableHttpServerConfig {
    let mut allowed_hosts = vec![
        "localhost".to_owned(),
        "127.0.0.1".to_owned(),
        "::1".to_owned(),
    ];
    if let Ok(url) = reqwest::Url::parse(public_url) {
        if let Some(host) = url.host_str() {
            allowed_hosts.push(host.to_owned());
            if let Some(port) = url.port() {
                allowed_hosts.push(format!("{host}:{port}"));
            }
        }
    }
    if let Ok(extra) = std::env::var("MORIED_MCP_ALLOWED_HOSTS") {
        allowed_hosts.extend(
            extra
                .split(',')
                .map(str::trim)
                .filter(|host| !host.is_empty())
                .map(str::to_owned),
        );
    }
    tracing::info!("MCP accepts these Host values: {:?}", allowed_hosts);

    StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts(allowed_hosts)
        .with_allowed_origins(Vec::<String>::new())
}
