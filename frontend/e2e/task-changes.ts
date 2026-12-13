import YAML from 'yaml';

// A stand-in for how moried makes and changes a task (`composed` and `changed` in
// `backend/src/mcp/task_tools.rs`, behind `POST /v2/tasks` and `POST /v2/task-changes`), for the
// mocked backend to answer with. moried's own tests hold the real one, which edits a note in place
// and checks every value; this follows it far enough for a test to see what a view asked for and
// what the note then holds, and refuses nothing.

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
