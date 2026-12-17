// What moried reads the body of a request as, for the stand-in to read it alike: serde's reading
// of JSON into moried's types, far enough to refuse with 422 what axum refuses -- a field left out
// that has no default, a value of the wrong type, a key a type that denies unknown ones does not
// know -- rather than answer it otherwise or throw, and to hand on what it takes as moried has it,
// a `null` read into an `Option` as nothing at all. Each shape names the Rust type it stands for.
//
// A list, which serde also reads a struct from, field by field in order, is refused for one: the
// web app sends none, and no test should come to rely on it.

// An `Option` may be left out or `null`; a field with a default may be left out, but is not
// `null`; any other must be given.
type Presence = 'required' | 'optional' | 'defaulted';

interface Struct {
    fields: Record<string, readonly [Shape, Presence]>;
    // `deny_unknown_fields`: a key the type does not know refuses the whole body.
    deny: boolean;
}

// `version` is a string that names a version, as `v2::named_version` reads one: a blank one names
// none, and is refused as one left out is.
type Shape = 'string' | 'version' | { list: Shape } | { oneOf: readonly string[] } | Struct;

// `StatusBody` in `backend/src/task_changes.rs`.
const STATUS_BODY: Struct = {
    deny: true,
    fields: {
        kind: ['string', 'required'],
        ...Object.fromEntries([
            'waiting_for', 'expected_by', 'contact', 'follow_up_at', 'blocked_by', 'hold_reason',
            'review_at', 'completed_at', 'completion_note', 'canceled_at', 'cancel_reason',
        ].map((key) => [key, ['string', 'optional'] as const])),
    },
};

// `TaskBody` in `backend/src/task_changes.rs`, whose fields all have defaults.
const TASK_BODY: Struct = {
    deny: true,
    fields: {
        ...Object.fromEntries([
            'title', 'body', 'lead_time', 'estimate', 'available_from', 'due_by', 'deadline',
        ].map((key) => [key, ['string', 'optional'] as const])),
        ...Object.fromEntries(['tags', 'due_by_alarms', 'deadline_alarms'].map((key) => [key, [{ list: 'string' }, 'optional'] as const])),
        status: [STATUS_BODY, 'optional'],
        // `Importance`, lower-cased.
        importance: [{ oneOf: ['low', 'medium', 'high'] }, 'optional'],
        clear: [{ list: 'string' }, 'defaulted'],
    },
};

// `v2::TaskChange` in `backend/src/main.rs`: `POST /v2/task-changes`.
export const TASK_CHANGE: Struct = {
    deny: true,
    fields: {
        path: ['string', 'required'],
        version: ['version', 'required'],
        change: [TASK_BODY, 'required'],
    },
};

// `v2::NewTasks` and `v2::NewTask`: `POST /v2/tasks`.
export const NEW_TASKS: Struct = {
    deny: true,
    fields: {
        tasks: [{ list: { deny: true, fields: { path: ['string', 'optional'], task: [TASK_BODY, 'required'] } } }, 'required'],
    },
};

// `v2::TaskDeletion`: `POST /v2/task-deletions`, which takes keys it does not know.
export const TASK_DELETION: Struct = {
    deny: false,
    fields: {
        path: ['string', 'required'],
        version: ['string', 'optional'],
    },
};

// `models::NoteSave`, an enum of the one variant: `PUT /notes/...`.
export const NOTE_SAVE: Struct = {
    deny: true,
    fields: {
        Save: [{
            deny: false,
            fields: { content: ['string', 'required'], message: ['string', 'required'], expected_etag: ['string', 'optional'] },
        }, 'required'],
    },
};

// The version a request names, read as moried reads one at every door (`models::version_named`):
// spelt as an ETag, whether it came weak or strong, quoted or bare, in either case, and nothing for
// a blank one, which names none.
export function versionNamed(version: string): string | undefined {
    const id = version.trim().replace(/^W\//, '').replace(/^"+|"+$/g, '').trim();
    return id === '' ? undefined : `"${id.toLowerCase()}"`;
}

// `body` as moried reads it into `shape`, or why it does not, as axum says so in its 422, shorter.
export function readBody(body: unknown, shape: Shape, where = 'request'): { value: unknown } | { unread: string } {
    if (shape === 'string' || shape === 'version') {
        if (typeof body !== 'string') {
            return { unread: `${where}: invalid type, expected a string` };
        }
        if (shape === 'version' && versionNamed(body) === undefined) {
            return { unread: `${where}: blank, which names no version: a change names the version of the note it was made of` };
        }
        return { value: body };
    }
    if ('list' in shape) {
        if (!Array.isArray(body)) {
            return { unread: `${where}: invalid type, expected a sequence` };
        }
        const items: unknown[] = [];
        for (const [index, item] of body.entries()) {
            const read = readBody(item, shape.list, `${where}[${index}]`);
            if ('unread' in read) {
                return read;
            }
            items.push(read.value);
        }
        return { value: items };
    }
    if ('oneOf' in shape) {
        return typeof body === 'string' && shape.oneOf.includes(body)
            ? { value: body }
            : { unread: `${where}: unknown variant, expected one of ${shape.oneOf.map((each) => `\`${each}\``).join(', ')}` };
    }
    if (body === null || typeof body !== 'object' || Array.isArray(body)) {
        return { unread: `${where}: invalid type, expected a struct` };
    }
    const given = body as Record<string, unknown>;
    const unknown = shape.deny ? Object.keys(given).find((key) => !Object.hasOwn(shape.fields, key)) : undefined;
    if (unknown !== undefined) {
        return { unread: `${where}: unknown field \`${unknown}\`` };
    }
    const fields: Record<string, unknown> = {};
    for (const [key, [field, presence]] of Object.entries(shape.fields)) {
        const value = given[key];
        if (value === undefined || (value === null && presence === 'optional')) {
            if (presence === 'required') {
                return { unread: `${where}: missing field \`${key}\`` };
            }
            continue;
        }
        const read = readBody(value, field, `${where}.${key}`);
        if ('unread' in read) {
            return read;
        }
        fields[key] = read.value;
    }
    return { value: fields };
}
