import axios from 'axios';
import { getAxios } from '@/axios';
import { encodePath } from '@/encode-path';
import YAML from 'yaml';
import type { PlanChange, PlansChanged } from '@/plans';
import { type Table, type TableAnswer, type TableChange, type TableChanged, type TableProblem, assembled, tagsHeld } from '@/tables';
import type { Status, TaskChange } from '@/task';


export type JsonValue =
    | { [k: string]: JsonValue }
    | JsonValue[]
    | string
    | number
    | boolean
    | null;

export type UUID = string;

// App
export interface Claim {
    sub: string;
    exp: number;
    email: string;
}

export interface UploadEntry {
    uuid: string;
    filename: string;
    status: string;
    statusMessage: string;
}

// Home and Calendar
//
// These mirror `metadata-schema.json`, which describes one `event` shape rather than the two
// mutually exclusive ones it used to: an event is a base occurrence, a list of occurrences, or a
// rule with adjustments to what the rule generates -- and may be more than one of those at once.

export type Weekday = 'sun' | 'mon' | 'tue' | 'wed' | 'thu' | 'fri' | 'sat';

export interface EventRepeat {
  freq: 'daily' | 'weekly' | 'monthly' | 'yearly';
  interval?: number;
  // A weekday, optionally ordinal-prefixed: `3wed` is the third Wednesday, `-1fri` the last Friday.
  byday?: string[];
  bymonthday?: number[];
  bymonth?: number[];
  // RFC 5545 defaults this to Monday; Google emits `WKST=SU` on most weekly rules.
  wkst?: Weekday;
  // An IANA zone name, and the one place in the format that is not an offset: expanding a rule
  // needs a zone's DST function, which no fixed offset carries.
  tz?: string;
  until?: string;
  count?: number;
}

export interface EventIcal {
  calendar?: string;
  uid: string;
  // Present when the note claims a single occurrence rather than the whole series.
  recurrence_id?: string;
}

// What an event and one of its occurrences both carry. `null`, from a key with nothing after it,
// is the key's absence wherever a text may be.
export interface EventFields {
  end?: string;
  finished?: boolean;
  color?: string | null;
  note?: string | null;
  // Overrides the map key for this occurrence, which is how a renamed occurrence is recorded.
  name?: string | null;
  location?: string | null;
  url?: string | null;
  // When it rings, as `alarms.ts` reads them: a list, or one string for a list of one. An empty
  // list silences it, and an unset value takes the category's and then the global ones. `null` is
  // what a key with nothing after it reads as, and is unset.
  alarms?: string | string[] | null;
}

export interface EventOccurrence extends EventFields {
  // The rule-generated occurrence this entry changes. Mutually exclusive with `start` in practice.
  at?: string;
  start?: string;
}

export interface MetadataEvent extends EventFields {
  start?: string;
  // The id of a category in `.mory/calendars.yaml`. Belongs to the event as a whole, so its
  // overrides and instances are always the same kind of thing as the event they belong to. `null`,
  // from a key with nothing after it, is none.
  category?: string | null;
  repeat?: EventRepeat;
  exclusions?: string[];
  overrides?: EventOccurrence[];
  instances?: EventOccurrence[];
  // The older spelling of `instances`. Still read, never written.
  times?: EventOccurrence[];
  ical?: EventIcal;
}

/// The explicitly listed occurrences of an event, under either spelling.
///
/// Replaces an `Array.isArray(ev.times)` test that decided between two shapes. That test could not
/// see `instances`, and the branch it fell through to read `ev.start` -- which for a list-only
/// event is `undefined`, and `dayjs(undefined)` is *now*, so the miss rendered a phantom event at
/// the current time rather than failing.
export function occurrencesOf(event: MetadataEvent): EventOccurrence[] {
  const listed = event.instances ?? event.times;
  return Array.isArray(listed) ? listed : [];
}

export interface Metadata {
  tags?: string[];
  events?: { [key: string]: MetadataEvent };
}

export interface ListEntry {
  path: string;
  metadata: Metadata;
}

export function validateEvent(event: any): boolean {
  if (typeof event.name !== "string") {
    console.error("%s: Event's name is not a string: %o", event.notePath, event);
    return false;
  }
  if (typeof event.start !== "string") {
    console.error("%s: Event's start is not a string: %o", event.notePath, event);
    return false;
  }
  if (typeof event.end !== "string" && typeof event.end !== "undefined") {
    console.error("%s: Event's end is neither a string nor the undefined: %o", event.notePath, event);
    return false;
  }
  if (typeof event.color !== "string") {
    console.error("%s: Event's color is not a string: %o", event.notePath, event);
    return false;
  }
  return true;
}

// Tasks
export interface Task {
  id: string;
  name: string;
  deadline: null | string;
  schedule: null | string;
  done: boolean;
  tags: string[];
  note: string;
}

export function isTask(task: any): task is Task {
  return 'id' in task
    && 'name' in task
    && 'deadline' in task
    && 'schedule' in task
    && 'done' in task
    && 'tags' in task
    && 'note' in task;
}

// Files
export interface Query {
  paths: Set<any>;
  tags: Set<any>;
  any: Set<any>;
}

export interface ListEntry2 {
  path: string;
  size: number;
  mime_type: string;
  // `task` is whatever the frontmatter held; `task-forest` gives it its shape, and every reader
  // type-checks it rather than trusting it.
  metadata: { tags: string[], events?: { [key: string]: MetadataEvent }, task?: unknown } | null;
  title: string | null;
  time: string;
  // Whether the file is anything but UTF-8 text, as moried reads it from what the file holds: its
  // name cannot say, for a file without an extension, or one `mime_guess` takes for another type.
  // Absent for text.
  binary?: boolean;
  // What some reader does not take of the file's frontmatter, one sentence each: fences the
  // readers find in different places, and keys the listing leaves out. Absent when there is none.
  unread?: string[];
  // The file's version, as the files API's ETag gives it, for a view changing what it lists to
  // name. Absent from a listing taken from a moried too old to give it.
  version?: string;
}

export function compareTags(a: string, b: string): number {
  const A = a.toUpperCase();
  const B = b.toUpperCase();
  if (A < B) {
    return -1;
  }
  if (A > B) {
    return 1;
  }
  return 0;
}

// APIs
export function login(user: string, password: string) {
  return getAxios().post(`/login`, {
    user: user,
    password: password,
  });
}

// The listing, or just what changed since a commit the client already holds.
//
// One tagged shape so the caller handles either uniformly. `commit` is the commit the returned
// rows actually describe, which may lag HEAD while the backend is still syncing; storing rows
// under that commit rather than under HEAD is what keeps the cache honest.
// `commit` is what the returned rows describe; `head` is where the repository actually is. They
// differ only while the backend is still syncing, and reporting both means the client can tell
// without spending a second request on `/v2/commits/head`.
//
// `schema` says what moried lists of a file, and moves when that changes for files whose content
// has not. A client keeps it with the listing and sends it back beside `since`: moried serves a
// delta only to a listing of its own schema, so one taken under another, or from a moried too old
// to say one, is replaced whole.
export type EntriesResponse =
  | { kind: 'full'; commit: string; head: string; schema?: number; entries: ListEntry2[] }
  | {
      kind: 'delta';
      commit: string;
      head: string;
      schema?: number;
      base: string;
      changed: ListEntry2[];
      deleted: string[];
    };

// Pass `since` to receive only what changed since that commit. The backend falls back to a full
// listing whenever a delta cannot be computed or would not pay, so a caller never has to handle
// a rejection -- only the two shapes above.
export async function getEntries(since?: string, schema?: number): Promise<EntriesResponse> {
  const params = since === undefined ? undefined : { since, schema };
  const res = await getAxios().get('/v2/entries', { params });
  return res.data as EntriesResponse;
}

// The zone moried reads a time written without an offset in, as an IANA name.
export async function getZone(): Promise<string> {
  const res = await getAxios().get('/v2/zone');
  return res.data;
}

// The ID of the repository's HEAD commit. Notes are files in a Git repository, so this
// identifies the exact state every other file API call observes, and is what the
// frontend's cache is validated against.
export async function getHeadCommitId(): Promise<string> {
  const res = await getAxios().get('/v2/commits/head');
  return res.data;
}

export function addNote(path: string, content: string) {
  return getAxios().put(`/notes/${encodePath(path)}`, {
    Save: {
      content: content,
      message: `Update ${path}`,
    },
  });
}

// Gives the file at `path` the name `name` where it stands, with the files under it -- a note's
// children take the new name with it -- in one commit, and gives what it renamed, the file first:
// nothing for a name it has already. moried lays the rename out, as it does for the `rename_note`
// tool, and answers a name holding a slash, or one in the way of another file, with why. With
// `dryRun` nothing is renamed, for the reason to be said before it is asked for.
export function renameNote(path: string, name: string, dryRun = false): Promise<[string, string][]> {
    return moveInTree('/v2/renames', { path, name, dry_run: dryRun });
}

// Moves a note into `folder` -- the directory a note covers to go under it, a folder no note
// covers, one nothing is in yet, or `''` for the top level -- with the files under it, in one
// commit, and gives what it renamed, the note first: nothing for a note already there. moried lays
// the move out, as it does for the `move_note` tool, so a move is the same whichever asks. With
// `dryRun` nothing is moved: the answer is what would be, and a move that would be refused is
// refused, for the reason to be said before it is asked for.
export function moveNote(path: string, folder: string, dryRun = false): Promise<[string, string][]> {
    return moveInTree('/v2/note-moves', { path, folder, dry_run: dryRun });
}

// Moves a task under the task at `parent`, or to the top of the task tree for `null`, with its
// subtasks, as `moveNote` moves a note: moried lays this move out too, as it does for `move_task`.
export function moveTask(path: string, parent: string | null, dryRun = false): Promise<[string, string][]> {
    return moveInTree('/v2/task-moves', { path, parent, dry_run: dryRun });
}

async function moveInTree(url: string, body: object): Promise<[string, string][]> {
    const response = await getAxios().post(url, body);
    const renames = response.data.renames as { from: string; to: string }[];
    return renames.map(({ from, to }) => [from, to]);
}

// Deletes a task, as moried deletes one for `delete_task`: it answers 409, with why, for one that
// still has anything under it, and 404 where there is no such file.
export async function deleteTask(path: string, version?: string): Promise<void> {
    await getAxios().post('/v2/task-deletions', { path, version });
}

// A task as moried wrote it: its path, the note there, and that note's version, which the next
// change of it names.
export interface TaskWritten {
    path: string;
    version: string;
    content: string;
}

// Changes a task as moried changes one for `update_task` and `set_task_dates`: the fields named,
// in place. `version` is the note the change was made of, which moried requires, and it answers
// 412 where what the change sets has moved on since, or where it holds no such version, as for
// `absent`. 404 says there is no note at `path`, and 409 why a change was refused. `commit` is
// null for a task that already said all of it, which passes whatever version it names: a change
// sent again, its answer lost, finds itself there.
export async function changeTask(
    path: string,
    version: string,
    change: TaskChange,
): Promise<{ commit: string | null; task: TaskWritten }> {
    const response = await getAxios().post('/v2/task-changes', { path, version, change });
    return response.data;
}

// Makes tasks, all of them in one commit or none, each at the path given: a task after another
// may be under it. 409 says why they were refused. Each is sent as its path and its task alone,
// whatever else a caller holds of it, since moried refuses the whole request over any other key.
export async function createTasks(
    tasks: readonly { path: string; task: TaskChange }[],
): Promise<{ commit: string; tasks: TaskWritten[] }> {
    const response = await getAxios().post('/v2/tasks', { tasks: tasks.map(({ path, task }) => ({ path, task })) });
    return response.data;
}

// Changes the day plans, each change made to what the one before left, in one commit or not at
// all. moried answers 409 with why for a change it refuses, as it tells the plan tools.
export async function changePlans(changes: readonly PlanChange[]): Promise<PlansChanged> {
    const response = await getAxios().post('/v2/plan-changes', { changes });
    return response.data as PlansChanged;
}

// The table of a note or of a CSV file, `null` where it is still what `etag` names. 404 says there is
// none, and 409 why the file does not read as one. The rows of `held`, the table as it was read last,
// are not sent again where they are the same.
export async function getTable(path: string, etag: string | undefined, held: Table | null): Promise<{ table: Table | null; etag: string | undefined }> {
    const response = await getAxios().get<TableAnswer>(`/v2/tables/${encodePath(path)}?holds=${tagsHeld(held).join(',')}`, {
        headers: etag ? { 'If-None-Match': etag } : {},
        validateStatus: (status) => status === 304 || status >= 200 && status < 300,
    });
    return { table: response.status === 304 ? null : assembled(response.data, held), etag: versionOf(response.headers.etag) };
}

// What is wrong in the tables the notes declare: each note with its problems, at most the first few
// hundred of `problem_count`.
export async function getTableProblems(): Promise<{ note: string; problems: TableProblem[]; problem_count: number }[]> {
    const response = await getAxios().get('/v2/tables');
    return response.data.tables;
}

// Changes a table, all of the changes in one commit or none. `version` is the table's, which the rows
// were counted in, `absent` where it has no CSV file yet. moried answers 409 with why for a change it refuses.
export async function changeTable(path: string, version: string, changes: readonly TableChange[]): Promise<TableChanged> {
    const response = await getAxios().post('/v2/table-changes', { path, version, changes });
    return response.data;
}

// A file's version as moried names it: its ETag, without the weak mark a proxy compressing the file
// on its way puts on it, as nginx does whenever it gzips one. The browser's cache, revalidating a
// file, can pass on moried's own tag instead, and one version must not read as two.
//
// None where the answer carries no ETag, or a blank one. moried names one for every file it serves
// and writes, but what stands between can drop it, and axios types a header as anything: a version
// typed as always there let a file read without one be saved over unchecked.
export function versionOf(etag: unknown): string | undefined {
    const version = typeof etag === 'string' ? etag.replace(/^W\//, '') : '';
    return version === '' ? undefined : version;
}

// A save refused before it was sent, of a file read without the version it was at. Sent without
// one, moried would write it whatever the file holds now, and sent as `absent`, would make it again
// where it was deleted since; so nothing is sent, and the reader is told why rather than that the
// file changed elsewhere, which need not be so. A first save of a file there was none of is not
// one: moried answers a read of no file with 404, which is read as `absent`.
export class ReadWithoutVersion extends Error {
    constructor(path: string) {
        super(`${path} was read without the version it was at, so this save could not be checked against it and was not made.`);
    }
}

// The file's text, `null` for a 304, and the version it is at, `undefined` where the answer named
// none. There being no file rejects with 404.
export async function getFile(path: string, etag?: string): Promise<{ content: string | null; etag: string | undefined }> {
    const response = await getAxios().get(`/v2/files/${encodePath(path)}`, {
        headers: etag ? { 'If-None-Match': etag } : {},
        // Axios otherwise parses a body that happens to be JSON, so a plan file of `{}`, which is
        // also YAML, would arrive as an object rather than as the text it holds.
        responseType: 'text',
        validateStatus: (status) => status === 304 || status >= 200 && status < 300,
    });
    return { content: response.status === 304 ? null : response.data, etag: versionOf(response.headers.etag) };
}

// Resolves to the ETag of what it wrote, which moried sends, or `undefined` where none came back.
export async function saveFileChecked(path: string, content: string, expectedETag: string): Promise<string | undefined> {
    const response = await getAxios().put(`/notes/${encodePath(path)}`, { Save: { content, message: `Update ${path}`, expected_etag: expectedETag } });
    return versionOf(response.headers?.etag);
}

// Saves a note over the version named, and resolves to what moried wrote and its version. The
// text is not always the text sent: moried gives a new note its `created_at` and puts back the
// one a note had, and says so by answering with the text it wrote instead.
export async function saveNoteChecked(path: string, content: string, expectedETag: string): Promise<{ version: string | undefined; content: string }> {
    const response = await getAxios().put(`/notes/${encodePath(path)}`, { Save: { content, message: `Update ${path}`, expected_etag: expectedETag } });
    const written: unknown = response.data?.content;
    return { version: versionOf(response.headers?.etag), content: typeof written === 'string' ? written : content };
}

// Why moried refused a write, as it says it: a path already taken, one that names no file, or a
// note's `created_at` given by hand.
// Its 409 and 400 carry the reason as text, where the error's own message gives only the status,
// and so does the 422 axum answers a body with that does not read as what the route takes: a field
// it does not know, or a value of the wrong type.
export function refusalOf(error: unknown): string | undefined {
    if (!axios.isAxiosError(error)) {
        return undefined;
    }
    const { status, data } = error.response ?? {};
    if ((status === 400 || status === 409 || status === 422) && typeof data === 'string' && data !== '') {
        return data;
    }
    return undefined;
}

// The status moried refused a request with, `undefined` where it did not answer.
export function statusOf(error: unknown): number | undefined {
    return axios.isAxiosError(error) ? error.response?.status : undefined;
}

export function getNote(path: string) {
  // As `getFile`: a note is text, and axios would parse one that happens to be JSON.
  return getAxios().get(`/notes/${encodePath(path)}`, { responseType: 'text' });
}

// Whether a path exists, without transferring its content. Used for the rename dialog's
// conflict check, which runs on every keystroke.
export async function noteExists(path: string): Promise<boolean> {
  const res = await getAxios().head(`/v2/files/${encodePath(path)}`, {
    validateStatus: (status) => (status >= 200 && status < 300) || status === 404,
  });
  return res.status !== 404;
}

// Deletes a file, and only at `version` where one is given: moried answers 412 for a file that
// has changed since, and leaves it. The version goes in the query, since a browser on another
// origin may send only the headers moried lists.
export function deleteNote(path: string, version?: string) {
  return getAxios().delete(`/notes/${encodePath(path)}`, version === undefined ? undefined : { params: { version } });
}

export function uploadFiles(fd: FormData) {
  return getAxios().post(`/files`, fd);
}

export type SearchMode = 'grep' | 'text' | 'semantic' | 'hybrid';

export interface SearchRequest {
  query: string;
  mode: SearchMode;
  limit?: number;
}

export interface SearchIndexStatus {
  state: 'ready' | 'updating' | 'error';
  indexed_commit: string | null;
  message?: string;
}

export interface SemanticIndexStatus {
  state: 'disabled' | 'indexing' | 'ready' | 'error';
  indexed: number;
  total: number;
  // Passages whose embedding was given up, and images whose description was.
  failed: number;
  failed_images: number;
}

export interface SearchWarning {
  code: string;
  message: string;
}

export type SearchSource = Exclude<SearchMode, 'hybrid'>;

export interface SearchHit {
  path: string;
  blob_id: string;
  passage_id: string;
  mime_type: string;
  title?: string;
  start_line?: number;
  end_line?: number;
  snippet: string;
  content_kind: 'source' | 'image_description' | 'row';
  /// Which row it is, for one of a table: `title` is then the row's, and `path` the CSV file it is in.
  row?: SearchedRow;
  sources: SearchSource[];
  score: number | null;
}

export interface SearchedRow {
  /// The note of its table, and that note's title.
  table: string;
  table_title?: string;
  /// Its place among the rows of the table, counted from 0.
  row: number;
  /// What it is named by, in a table with a key.
  key?: string;
  /// The address it holds.
  url?: string;
}

export interface SearchResponse {
  requested_mode: SearchMode;
  executed_modes: SearchMode[];
  commit: string;
  head: string;
  lexical: SearchIndexStatus;
  semantic: SemanticIndexStatus;
  warnings: SearchWarning[];
  hits: SearchHit[];
}

export interface SearchStatusResponse {
  commit: string;
  head: string;
  lexical: SearchIndexStatus;
  semantic: SemanticIndexStatus;
}

export function searchNotes(request: SearchRequest, signal?: AbortSignal) {
  return getAxios().post<SearchResponse>('/v2/search', request, { signal });
}

export async function getSearchStatus(signal?: AbortSignal): Promise<SearchStatusResponse> {
  const response = await getAxios().get<SearchStatusResponse>('/v2/search/status', { signal });
  return response.data;
}

// What moried lists of one commit's images that semantic search cannot read.
export interface ImageSearchReport {
    commit: string;
    // Whether images are described at all; where they are not, none is missing for its own sake.
    described: boolean;
    // Given up, with what the provider or ImageMagick said, if moried recorded it.
    undescribed: { path: string; failure: string | null }[];
    // Scaled down so far to be described that text in them is likely too small to read.
    shrunk: { path: string; width: number; height: number; sent_width: number; sent_height: number }[];
}

export async function getSearchImages(signal?: AbortSignal): Promise<ImageSearchReport> {
    const response = await getAxios().get<ImageSearchReport>('/v2/search/images', { signal });
    return response.data;
}

// Indexing that has stopped on a failure only an admin can fix, such as a rejected API key. It
// stays stopped until moried restarts.
export interface IndexingStop {
    work: 'embeddings' | 'image_descriptions';
    message: string;
}

export interface IndexingResponse {
    stopped: IndexingStop[];
}

export async function getIndexing(signal?: AbortSignal): Promise<IndexingResponse> {
    const response = await getAxios().get<IndexingResponse>('/v2/search/indexing', { signal });
    return response.data;
}

export interface TaskData {
    tasks: { backlog: Task[], scheduled: { [key: string]: Task[] } };
    groups: { name: string, filter: string }[];
}

export async function getTaskData(eTag?: string): Promise<[string | undefined, TaskData | null]> {
    const headers: Record<string, string> = {};
    if (eTag) {
        headers['If-None-Match'] = eTag;
    }
    const request = (path: string) => getAxios().get(`/v2/files/${path}`, {
        headers: headers,
        // As `getFile`: the YAML is parsed below, and axios would hand over one that is also JSON
        // as an object, which `YAML.parse` throws on.
        responseType: 'text',
        validateStatus: (status) => (status >= 200 && status < 300) || status === 304,
    });
    const res = await request(TASK_DATA_PATH);
    if (res.status === 304) {
        return [versionOf(res.headers.etag), null];
    }
    else {
        const data = YAML.parse(res.data) as TaskData;

        // Give a unique ID to each task if missing
        data.tasks.backlog.forEach((task) => task.id = task.id ?? crypto.randomUUID());
        for (const tasks of Object.values(data.tasks.scheduled)) {
            tasks.forEach((task) => task.id = task.id ?? crypto.randomUUID());
        }

        return [versionOf(res.headers.etag), data];
    }
}

export const TASK_DATA_PATH = '.mory/tasks-v1.yaml';


export interface TaskAssessmentResponse {
    quality_score: number;
    suggestions: string[];
    feedback: string;
    note_suggestions: string[];
}

// Calendar import
//
// These mirror the backend's `/v2/imported-events`. An imported occurrence is read-only until it
// is converted, so it is deliberately not a `MetadataEvent`: it has no note behind it, and the
// identity it carries -- `uid` plus `recurrence_id` -- is what a converted note records to shadow
// it.

export interface ImportedOccurrence {
  calendar: string;
  uid: string;
  /// Present on every occurrence, not only the ones a feed marks as modified.
  recurrence_id: string;
  name: string;
  start: string;
  end?: string;
  note?: string;
  location?: string;
  url?: string;
}

/// What converting a whole series to a note needs, keyed by uid.
export interface ImportedSeries {
  name: string;
  start: string;
  end?: string;
  /// Absent when the feed's rule cannot be said in mory's dialect, which is what makes conversion
  /// fall back to listing the occurrences.
  repeat?: EventRepeat;
  exclusions?: string[];
  overrides?: EventOccurrence[];
  /// Occurrences the rule does not generate -- iCal's `RDATE`.
  instances?: EventOccurrence[];
  note?: string;
  location?: string;
  url?: string;
  /// iCal properties mory has no key for, written into the converted note's body.
  unmapped?: Record<string, string>;
}

export interface ImportedCalendarReport {
  id: string;
  name: string;
  color: string | null;
  /// `null` when the feed was read. One dead feed is reported here rather than failing the request.
  error: string | null;
}

export interface ImportedEventsResponse {
  calendars: ImportedCalendarReport[];
  events: ImportedOccurrence[];
  series: Record<string, ImportedSeries>;
  truncated: boolean;
}

export async function getImportedEvents(
  start: string,
  end: string,
): Promise<ImportedEventsResponse> {
  const axios = await getAxios();
  const response = await axios.get('/v2/imported-events', { params: { start, end } });
  return response.data;
}

// Event alarms, which moried sends as Web Push; see `backend/src/push.rs`.
export interface PushSubscriptionRequest {
    endpoint: string;
    keys: { p256dh: string; auth: string };
}

/// The key a browser subscribes to moried's pushes with, base64url-encoded.
export async function getPushKey(): Promise<string> {
    const axios = await getAxios();
    const response = await axios.get('/v2/push/key');
    return response.data;
}

export async function putPushSubscription(subscription: PushSubscriptionRequest): Promise<void> {
    const axios = await getAxios();
    await axios.put('/v2/push/subscription', subscription);
}

export async function deletePushSubscription(endpoint: string): Promise<void> {
    const axios = await getAxios();
    await axios.delete('/v2/push/subscription', { data: { endpoint } });
}

export async function runAiAction(prompt: string): Promise<string> {
    const axios = await getAxios();
    const response = await axios.post('/v2/ai-action', { prompt: prompt });
    return response.data.text;
}

export async function assessTask(task: { 
    title: string; 
    tags?: string[];
    status?: Status;
    importance?: 'low' | 'medium' | 'high';
    available_from?: string;
    due_by?: string;
    deadline?: string;
    note?: string;
}, ancestorTitles: string[], instructions: string): Promise<TaskAssessmentResponse> {
    const axios = await getAxios();
    const response = await axios.post('/v2/assess-task', {
        instructions,
        ancestor_titles: ancestorTitles,
        title: task.title,
        tags: task.tags,
        status: task.status,
        importance: task.importance,
        available_from: task.available_from,
        due_by: task.due_by,
        deadline: task.deadline,
        note: task.note,
    });
    return response.data;
}
