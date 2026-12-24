import { nowLocal } from '@/time';
import { type Importance, readImportance } from '@/urgency';

import { type TaskAlarms, alarmValueProblems } from '@/alarms';
import type { UUID } from '@/api';
import { stringifyQuotingIndented } from '@/frontmatter';

export { UUID };

export interface BacklogStatus {
    kind: 'backlog';
}

export interface TodoStatus {
    kind: 'todo';
}

export interface InProgressStatus {
    kind: 'in_progress';
}

export interface WaitingStatus {
    kind: 'waiting';
    waiting_for: string;
    expected_by?: string;
    contact?: string;
    follow_up_at?: string;
}

export interface BlockedStatus {
    kind: 'blocked';
    blocked_by: string;
}

export interface OnHoldStatus {
    kind: 'on_hold';
    hold_reason: string;
    review_at?: string;
}

export interface DoneStatus {
    kind: 'done';
    completed_at: string; // ISO datetime
    completion_note?: string;
}

export interface CanceledStatus {
    kind: 'canceled';
    canceled_at: string; // ISO datetime
    cancel_reason: string;
}

export type Status =
    | BacklogStatus
    | TodoStatus
    | InProgressStatus
    | WaitingStatus
    | BlockedStatus
    | OnHoldStatus
    | DoneStatus
    | CanceledStatus;

export type StatusKind = Status['kind'];

export const STATUS_LABEL: Record<StatusKind, string> = {
    backlog: 'Backlog',
    todo: 'To do',
    in_progress: 'In progress',
    waiting: 'Waiting',
    blocked: 'Blocked',
    on_hold: 'On hold',
    done: 'Done',
    canceled: 'Canceled',
};

// Every status, in the order they are listed and drawn.
export const STATUS_KINDS = Object.keys(STATUS_LABEL) as StatusKind[];

// Backlog is To do not yet committed to, so the two trade places freely and Backlog can go
// anywhere To do can.
export const STATUS_TRANSITION = {
    backlog: ['todo', 'in_progress', 'waiting', 'blocked', 'on_hold', 'done', 'canceled'],
    todo: ['backlog', 'in_progress', 'waiting', 'blocked', 'on_hold', 'done', 'canceled'],
    in_progress: ['waiting', 'blocked', 'on_hold', 'done', 'canceled'],
    waiting: ['in_progress', 'blocked', 'on_hold', 'done', 'canceled'],
    blocked: ['in_progress', 'waiting', 'on_hold', 'done', 'canceled'],
    on_hold: ['in_progress', 'waiting', 'blocked', 'done', 'canceled'],
    done: [],
    canceled: [],
} as const satisfies Record<StatusKind, readonly StatusKind[]>;

// A task's status as every reader takes it: a mapping whose `kind` is one of `STATUS_KINDS`. A
// note in the task tree is a task by its path alone -- the tree, `TaskHierarchy` and the plans all
// count it -- so one without a status is still a task, only one none of them knows the status of:
// `missing` when nothing is written, which the editor can fill in, and `unread` with why when
// something is written that no reader takes, which a save would replace. The web app draws a task
// without one as Backlog, and `list_tasks` lists it without one.
export type StatusReading =
    | { status: Status }
    | { missing: string }
    | { unread: string };

function isMapping(value: unknown): value is Record<string, unknown> {
    return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function readStatus(metadata: unknown): StatusReading {
    if (metadata === null || metadata === undefined) {
        return { missing: 'Has no frontmatter, so no task: block.' };
    }
    if (!isMapping(metadata)) {
        return { unread: 'Its frontmatter is not a mapping.' };
    }
    const task = metadata.task;
    if (task === null || task === undefined) {
        return { missing: 'Has no task: block.' };
    }
    if (!isMapping(task)) {
        return { unread: `Its task: is ${JSON.stringify(task)}, not a mapping.` };
    }
    const status = task.status;
    if (status === null || status === undefined) {
        return { missing: 'Its task: block has no status.' };
    }
    if (!isMapping(status) || !(STATUS_KINDS as unknown[]).includes(status.kind)) {
        return { unread: `Its status ${JSON.stringify(status)} has no kind among ${STATUS_KINDS.join(', ')}.` };
    }
    return { status: status as unknown as Status };
}

// The keys the task editor has a field for, as a note names them.
// `start_at` is the older spelling of `available_from`, read where that is unset.
export const EDITOR_KEYS = ['tags', 'importance', 'lead_time', 'estimate', 'available_from', 'start_at', 'due_by', 'deadline', 'alarms'] as const;
export type EditorKey = typeof EDITOR_KEYS[number];

const ALARM_KEYS = new Set(['due_by', 'deadline']);

// The keys of a note's frontmatter whose value the task editor does not read, each with the value
// as written. Its field would show such a key as empty and the save would write that empty back,
// so the editor shows the field empty, keeps the value as written by asking moried for nothing of
// it (`changeOf`), and refuses a save that changes the field. `tags` is at the top level, the rest
// under `task:`. A numeric `importance` is the older task model's, read as low, medium or high or
// as unrated, which its field shows, so it is not among them: it is replaced once that field is
// changed.
export function unreadEditorKeys(metadata: unknown): Partial<Record<EditorKey, string>> {
    const unread: Partial<Record<EditorKey, string>> = {};
    if (!isMapping(metadata)) {
        return unread;
    }
    const set = (value: unknown) => value !== undefined && value !== null;
    const tags = metadata.tags;
    if (set(tags) && !(Array.isArray(tags) && tags.every((tag) => typeof tag === 'string'))) {
        unread.tags = JSON.stringify(tags);
    }
    const task = isMapping(metadata.task) ? metadata.task : {};
    if (set(task.importance) && typeof task.importance !== 'number' && readImportance(task.importance) === undefined) {
        unread.importance = JSON.stringify(task.importance);
    }
    if (set(task.lead_time) && typeof task.lead_time !== 'string') {
        unread.lead_time = JSON.stringify(task.lead_time);
    }
    if (set(task.estimate) && typeof task.estimate !== 'string') {
        unread.estimate = JSON.stringify(task.estimate);
    }
    // A date is the editor's as a string, which the date field shows as written, empty or not as
    // a date included; an empty one is read as unset, and saved as unset.
    for (const key of ['available_from', 'due_by', 'deadline'] as const) {
        if (set(task[key]) && typeof task[key] !== 'string') {
            unread[key] = JSON.stringify(task[key]);
        }
    }
    if (!set(task.available_from) && set(task.start_at) && typeof task.start_at !== 'string') {
        unread.start_at = JSON.stringify(task.start_at);
    }
    const alarms = task.alarms;
    if (set(alarms) && (!isMapping(alarms)
        || Object.keys(alarms).some((key) => !ALARM_KEYS.has(key))
        || [...ALARM_KEYS].some((key) => alarmValueProblems(alarms[key]).length > 0))) {
        unread.alarms = JSON.stringify(alarms);
    }
    return unread;
}

export interface Task {
    created_at?: string;
    uuid: UUID;
    title: string;
    tags: string[];
    // Absent only for a note in the task tree that holds none yet (`readStatus`), which `changeOf`
    // refuses to ask for until one is chosen.
    status?: Status;
    importance?: Importance;
    available_from?: string;
    lead_time?: string;
    // How long the work left takes (`estimateMinutes`), which a planned day is filled with.
    estimate?: string;
    // The note as it was read, which a save edits rather than regenerates, and the ETag it was read
    // at, which the save is checked against so that it cannot undo a change made since.
    source?: string;
    etag?: string;
    due_by?: string;
    deadline?: string;
    // When `due_by` and `deadline` ring, where this task says so: asked for with the date they are
    // of (`changeOf`).
    alarms?: TaskAlarms;
    // What the note holds between its frontmatter and its title, which the editor does not show,
    // and says a save keeps: moried changes the title and the note where they stand.
    beforeTitle?: string;
    // The keys the note holds in a shape the editor does not read (`unreadEditorKeys`), which
    // `changeOf` asks nothing of, whatever the task says.
    unread?: Partial<Record<EditorKey, string>>;
    note: string;
}

export function nextOptions(from: StatusKind): readonly StatusKind[] {
    return STATUS_TRANSITION[from] ?? [];
}

// The statuses that carry fields besides their kind, which `TaskStatusFields` shows. The rest are
// their kind alone.
const KINDS_WITH_FIELDS: ReadonlySet<StatusKind> = new Set<StatusKind>(['waiting', 'blocked', 'on_hold', 'done', 'canceled']);

export function hasFields(kind: StatusKind): boolean {
    return KINDS_WITH_FIELDS.has(kind);
}

// What a task switched to `kind` starts with. Done and Canceled say when, and that is now.
export function makeDefaultStatus(kind: StatusKind): Status {
    const now = nowLocal();
    switch (kind) {
        case 'backlog': return { kind: 'backlog' };
        case 'todo': return { kind: 'todo' };
        case 'in_progress': return { kind: 'in_progress' };
        case 'waiting': return { kind: 'waiting', waiting_for: '' };
        case 'blocked': return { kind: 'blocked', blocked_by: '' };
        case 'on_hold': return { kind: 'on_hold', hold_reason: '' };
        case 'done': return { kind: 'done', completed_at: now };
        case 'canceled': return { kind: 'canceled', canceled_at: now, cancel_reason: '' };
    }
}

// A status as a note is to hold it: an optional field left empty is left out, rather than written
// as an empty string or as the null a cleared field gives, which the schema does not allow.
export function withoutBlanks(status: Status): Status {
    return Object.fromEntries(Object.entries(status).filter(
        ([, value]) => value !== null && value !== undefined && String(value).trim() !== '',
    )) as Status;
}

export function canTransition(from: StatusKind, to: StatusKind): boolean {
    if (to === from) { return true; }  // Allow no-op (same status)
    return nextOptions(from).includes(to);
}

// What moried may be asked to remove from a task (`TaskBody.clear` in
// `backend/src/task_changes.rs`).
export type ClearableKey =
    | 'importance' | 'lead_time' | 'estimate'
    | 'available_from' | 'due_by' | 'deadline'
    | 'due_by_alarms' | 'deadline_alarms';

// What a task is to hold, as moried is asked for it (`TaskBody`): all of a new task, or, of one
// there already, only what is to change. moried decides what comes of it, in the note, as it does
// for `update_task` and `set_task_dates`: it checks each value and edits the note in place, so
// what is not named here keeps every byte.
export interface TaskChange {
    title?: string;
    body?: string;
    tags?: string[];
    // Whole: what it is to be, rather than the fields to add to the one there.
    status?: Status;
    importance?: Importance;
    lead_time?: string;
    estimate?: string;
    available_from?: string;
    due_by?: string;
    deadline?: string;
    due_by_alarms?: string[];
    deadline_alarms?: string[];
    clear?: ClearableKey[];
}

// Whether two values are written alike, whatever order their keys are in.
function alike(a: unknown, b: unknown): boolean {
    const ordered = (value: unknown): unknown => value !== null && typeof value === 'object' && !Array.isArray(value)
        ? Object.fromEntries(Object.entries(value).sort(([x], [y]) => x < y ? -1 : x > y ? 1 : 0).map(([key, each]) => [key, ordered(each)]))
        : value;
    return JSON.stringify(ordered(a)) === JSON.stringify(ordered(b));
}

// What moried is asked for to make the task the editor holds, `after`, of the note it was read
// from as `before`; or, with no `before`, to make it anew.
//
// Only what differs is named, so a save changes nothing the reader did not: a key the editor
// does not read (`unread`) has an empty field that never differs, and what stands before the
// title is not the editor's to send. A date's alarms go with the date: emptied, it takes them
// along, but those of a date the note never gave are the note's, and stay.
export function changeOf(before: Task | undefined, after: Task): TaskChange {
    if (after.status === undefined) {
        throw new Error('A task is written with a status.');
    }
    const status = withoutBlanks(after.status);
    if (before === undefined) {
        return {
            title: after.title,
            ...(after.note.trim() !== '' ? { body: after.note } : {}),
            ...(after.tags.length > 0 ? { tags: [...after.tags] } : {}),
            status,
            ...(after.importance ? { importance: after.importance } : {}),
            ...(after.lead_time ? { lead_time: after.lead_time } : {}),
            ...(after.estimate ? { estimate: after.estimate } : {}),
            ...(after.available_from ? { available_from: after.available_from } : {}),
            ...(after.due_by ? { due_by: after.due_by } : {}),
            ...(after.deadline ? { deadline: after.deadline } : {}),
            ...(after.alarms?.due_by ? { due_by_alarms: [...after.alarms.due_by] } : {}),
            ...(after.alarms?.deadline ? { deadline_alarms: [...after.alarms.deadline] } : {}),
        };
    }
    const unread = new Set(Object.keys(after.unread ?? {}));
    const change: TaskChange = {};
    const clear: ClearableKey[] = [];
    if (after.title !== before.title) {
        change.title = after.title;
    }
    if (after.note !== before.note) {
        change.body = after.note;
    }
    if (!unread.has('tags') && !alike(after.tags, before.tags)) {
        change.tags = [...after.tags];
    }
    if (before.status === undefined || !alike(status, withoutBlanks(before.status))) {
        change.status = status;
    }
    for (const key of ['importance', 'lead_time', 'estimate', 'available_from', 'due_by', 'deadline'] as const) {
        // `available_from` is read from the older `start_at` where a note has only that, which
        // moried removes with it.
        if (unread.has(key) || (key === 'available_from' && unread.has('start_at'))) {
            continue;
        }
        const was = before[key] || undefined;
        const is = after[key] || undefined;
        if (is === was) {
            continue;
        }
        if (is === undefined) {
            clear.push(key);
        }
        else {
            // One assignment for six keys of two types, each given its own.
            (change as Record<string, string>)[key] = is;
        }
    }
    if (!unread.has('alarms')) {
        for (const date of ['due_by', 'deadline'] as const) {
            const was = before.alarms?.[date];
            const is = after.alarms?.[date];
            if (is !== undefined && !alike(is, was)) {
                change[`${date}_alarms`] = [...is];
            }
            else if (is === undefined && was !== undefined && before[date] && !unread.has(date)) {
                clear.push(`${date}_alarms`);
            }
        }
    }
    return clear.length > 0 ? { ...change, clear } : change;
}

// All the editor held of a task, laid out as a note holds one, for its reader to copy where a save
// failed once the editor was closed. It is text for them to take from: what a note is given is
// moried's to write (`changeOf`).
export function draftText(task: Task): string {
    const { title, body, tags, due_by_alarms: dueBy, deadline_alarms: deadline, ...fields } = changeOf(undefined, task);
    const alarms = { ...(dueBy ? { due_by: dueBy } : {}), ...(deadline ? { deadline } : {}) };
    const frontmatter = stringifyQuotingIndented({
        ...(tags ? { tags } : {}),
        task: { ...fields, ...(Object.keys(alarms).length > 0 ? { alarms } : {}) },
    }, { indent: 4, lineWidth: 0 });
    return `---\n${frontmatter}---\n\n# ${title}\n\n${body ?? ''}`;
}
