import YAML from 'yaml';
import { MORIED_SCALARS } from '../src/frontmatter';

// A stand-in for how moried makes and changes a task (`composed` and `changed` in
// `backend/src/mcp/task_tools.rs`, behind `POST /v2/tasks` and `POST /v2/task-changes`), for the
// mocked backend to answer with. moried's own tests hold the real one, which edits a note in place
// and checks every value; this follows it far enough for a test to see what a view asked for and
// what the note then holds, and refuses no value: only a request moried could not read at all.

export interface TaskBody {
    title?: string;
    body?: string;
    tags?: string[];
    status?: Record<string, unknown>;
    importance?: string;
    lead_time?: string;
    estimate?: string;
    available_from?: string;
    due_by?: string;
    deadline?: string;
    due_by_alarms?: string[];
    deadline_alarms?: string[];
    clear?: string[];
}

const MEASURES = ['importance', 'lead_time', 'estimate'] as const;
const DATES = ['available_from', 'due_by', 'deadline'] as const;
const ALARMS = ['due_by', 'deadline'] as const;

// The keys moried reads in each part of a request, every one of which it declares with
// `deny_unknown_fields`: a key besides these refuses the whole request, as axum answers a body
// that does not deserialize, with 422.
const BODY_KEYS = ['title', 'body', 'tags', 'status', ...MEASURES, ...DATES, 'due_by_alarms', 'deadline_alarms', 'clear'];
const STATUS_KEYS = [
    'kind', 'waiting_for', 'expected_by', 'contact', 'follow_up_at', 'blocked_by', 'hold_reason',
    'review_at', 'completed_at', 'completion_note', 'canceled_at', 'cancel_reason',
];

function unknownKey(value: unknown, known: readonly string[], where: string): string | undefined {
    const key = Object.keys(value as object).find((each) => !known.includes(each));
    return key === undefined ? undefined : `${where}: unknown field \`${key}\``;
}

function unknownInBody(body: TaskBody, where: string): string | undefined {
    return unknownKey(body, BODY_KEYS, where)
        ?? (body.status === undefined ? undefined : unknownKey(body.status, STATUS_KEYS, `${where}.status`));
}

// What moried would refuse to deserialize in the body of `POST /v2/task-changes` (`TaskChange` in
// `backend/src/main.rs`), or `undefined` for one it reads.
export function unreadChange(request: object): string | undefined {
    // A change names the version it was made of: moried reads none of a change without one.
    const { version } = request as { version?: unknown };
    if (version === undefined) {
        return 'request: missing field `version`';
    }
    if (typeof version !== 'string') {
        return 'request.version: invalid type, expected a string';
    }
    return unknownKey(request, ['path', 'version', 'change'], 'request')
        ?? unknownInBody((request as { change: TaskBody }).change, 'change');
}

// The same of `POST /v2/tasks` (`NewTasks` and `NewTask`).
export function unreadCreation(request: object): string | undefined {
    const tasks = (request as { tasks: { task: TaskBody }[] }).tasks;
    return unknownKey(request, ['tasks'], 'request')
        ?? tasks.map((task, index) => unknownKey(task, ['path', 'task'], `tasks[${index}]`)
            ?? unknownInBody(task.task, `tasks[${index}].task`)).find((why) => why !== undefined);
}

// A note cut into its frontmatter, without the fences, and what follows them.
function parts(text: string): { frontmatter: string | null; rest: string } {
    const fenced = /^---\r?\n([\s\S]*?)^---\r?\n?/m.exec(text);
    return fenced !== null && fenced.index === 0
        ? { frontmatter: fenced[1], rest: text.slice(fenced[0].length) }
        : { frontmatter: null, rest: text };
}

function write(doc: YAML.Document, rest: string): string {
    return `---\n${doc.toString({ indent: 4, lineWidth: 0, flowCollectionPadding: false })}---\n${rest}`;
}

// The note a new task is written as: its frontmatter, then its title, then its body.
export function composed(task: TaskBody, createdAt: string): string {
    const alarms = Object.fromEntries(ALARMS.flatMap((date) => {
        const list = task[`${date}_alarms`];
        return list === undefined ? [] : [[date, list]];
    }));
    const block = {
        ...Object.fromEntries(MEASURES.flatMap((key) => task[key] === undefined ? [] : [[key, task[key]]])),
        status: task.status ?? { kind: 'backlog' },
        ...(Object.keys(alarms).length > 0 ? { alarms } : {}),
        ...Object.fromEntries(DATES.flatMap((key) => task[key] === undefined ? [] : [[key, task[key]]])),
    };
    const doc = new YAML.Document({
        task: block,
        created_at: createdAt,
        ...(task.tags === undefined ? {} : { tags: task.tags }),
    });
    const body = (task.body ?? '').trim();
    return write(doc, `\n# ${(task.title ?? '').trim()}\n${body === '' ? '' : `\n${body}\n`}`);
}

// Whether `madeOf`, the note a change was made of, and `now`, the note as it stands, hold alike
// what `change` sets, as `reads_alike` in `backend/src/mcp/task_tools.rs` decides: then moried
// makes the change of `now`, and refuses it otherwise. Its title, the text under it, and the keys
// under `task:` it names, a status whole and the alarms whole.
export function readsAlike(madeOf: string, now: string, change: TaskBody): boolean {
    const read = (text: string) => {
        const { frontmatter, rest } = parts(text);
        const lines = rest.split('\n');
        // The first level-1 heading, ATX or Setext: a line of text underlined with `=`.
        const at = lines.findIndex((line, i) => /^# \S/.test(line)
            || (/^\S/.test(line) && !/^#/.test(line) && (i === 0 || lines[i - 1].trim() === '') && /^=+[ \t]*$/.test(lines[i + 1] ?? '')));
        const setext = at !== -1 && !lines[at].startsWith('# ');
        return {
            // Read as moried reads YAML: `017` is text to it, as `'017'` is.
            meta: (YAML.parse(frontmatter ?? '', MORIED_SCALARS) ?? {}) as Record<string, unknown>,
            title: at === -1 ? '' : (setext ? lines[at] : lines[at].slice(2)).trim(),
            body: at === -1 ? rest : lines.slice(at + (setext ? 2 : 1)).join('\n'),
        };
    };
    const [before, after] = [read(madeOf), read(now)];
    const named = (key: string) => (change as Record<string, unknown>)[key] !== undefined || (change.clear ?? []).includes(key);
    const keys: string[][] = [
        ...(change.tags === undefined ? [] : [['tags']]),
        ...(change.status === undefined ? [] : [['task', 'status']]),
        ...[...MEASURES, ...DATES].filter(named).map((key) => ['task', key]),
        ...(named('available_from') ? [['task', 'start_at']] : []),
        ...(ALARMS.some((date) => named(`${date}_alarms`)) ? [['task', 'alarms']] : []),
    ];
    // A mapping is the same whatever order its keys are written in, as moried compares one.
    const canonical = (value: unknown): unknown => value === null || typeof value !== 'object'
        ? value
        : Array.isArray(value)
            ? value.map(canonical)
            : Object.fromEntries(Object.entries(value).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)).map(([key, each]) => [key, canonical(each)]));
    const at = (meta: Record<string, unknown>, key: string[]) =>
        JSON.stringify(canonical(key.reduce<unknown>((value, name) => (value as Record<string, unknown> | undefined)?.[name], meta)));
    return (change.title === undefined || before.title === after.title)
        && (change.body === undefined || before.body === after.body)
        && keys.every((key) => at(before.meta, key) === at(after.meta, key));
}

// The note `text` with what `change` names changed, and the rest of it kept.
export function changed(text: string, change: TaskBody): string {
    const { frontmatter, rest } = parts(text);
    const doc = YAML.parseDocument(frontmatter ?? '');
    if (!YAML.isMap(doc.contents)) {
        doc.contents = doc.createNode({}) as YAML.Document['contents'];
    }
    const before = doc.toString();
    if (change.tags !== undefined) {
        doc.set('tags', change.tags);
    }
    if (change.status !== undefined) {
        doc.setIn(['task', 'status'], change.status);
    }
    for (const key of [...MEASURES, ...DATES]) {
        if (change[key] !== undefined) {
            doc.setIn(['task', key], change[key]);
            if (key === 'available_from') {
                doc.deleteIn(['task', 'start_at']);
            }
        }
    }
    for (const date of ALARMS) {
        const list = change[`${date}_alarms`];
        if (list !== undefined) {
            doc.setIn(['task', 'alarms', date], list);
        }
    }
    for (const key of change.clear ?? []) {
        if (key.endsWith('_alarms')) {
            doc.deleteIn(['task', 'alarms', key.slice(0, -'_alarms'.length)]);
            const left = doc.getIn(['task', 'alarms']);
            if (YAML.isMap(left) && left.items.length === 0) {
                doc.deleteIn(['task', 'alarms']);
            }
        }
        else {
            doc.deleteIn(['task', key]);
            if (key === 'available_from') {
                doc.deleteIn(['task', 'start_at']);
            }
        }
    }
    // The first `# ` line is the title, and what follows it the body: enough for the notes the
    // tests hold, none of which has a heading in a quote or a fence.
    const lines = rest.split('\n');
    const at = lines.findIndex((line) => /^# \S/.test(line));
    let head = at === -1 ? '' : lines.slice(0, at + 1).join('\n');
    let body = at === -1 ? rest : `\n${lines.slice(at + 1).join('\n')}`;
    if (change.title !== undefined) {
        head = at === -1 ? `\n# ${change.title.trim()}` : [...lines.slice(0, at), `# ${change.title.trim()}`].join('\n');
        if (at === -1) {
            body = body.trim() === '' ? '\n' : `\n\n${body.replace(/^\n+/, '')}`;
        }
    }
    if (change.body !== undefined) {
        const next = change.body.replace(/^\n+/, '').trimEnd();
        body = next === '' ? '\n' : `\n\n${next}\n`;
    }
    const edited = `${head}${body}`;
    if (doc.toString() === before && edited === rest) {
        return text;
    }
    return frontmatter === null && doc.toString() === before ? edited : write(doc, edited);
}
