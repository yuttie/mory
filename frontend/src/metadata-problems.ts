// What `metadata-schema.json` finds wrong with a note's frontmatter, in words, and where.
//
// The health page says it for every note, and the note view for the one it shows, in the sidebar
// and at the mistake itself in the editor, so one mistake reads the same in all three.

import Ajv from 'ajv';
import type { DefinedError } from 'ajv';

import { estimateMinutes } from '@/estimate';
import { isCalendarReadable, toWallClock } from '@/events';
import metadataSchema from '@/metadata-schema.json';
import { isMapping } from '@/metadata-shape';
import { isPlanDate } from '@/plans';
import { readDatetime } from '@/recurrence';
import { isImageName } from '@/tables';
import { isWrittenTaskDate, taskInstant } from '@/urgency';

/// One mistake.
export interface MetadataProblem {
    /// Where the value at fault is, as the JSON pointer Ajv gives: `/events/MTG/repeat`, and an
    /// empty one for the whole.
    at: string;
    /// The key there that is the mistake, where it is a key and not the value: one the schema does
    /// not know, or one that needs another beside it.
    key?: string;
    message: string;
}

// What the older task model stored, which the task editor rewrites on its next save.
const LEGACY_TASK_KEYS = ['urgency', 'progress', 'scheduled_dates', 'start_at'];

/// The keys under which a task still holds what the older task model stored: that model's own, and an
/// `importance` that is a number.
export function legacyTaskKeys(task: Readonly<Record<string, unknown>>): string[] {
    return [
        ...LEGACY_TASK_KEYS.filter((key) => Object.hasOwn(task, key)),
        ...(typeof task.importance === 'number' ? ['importance'] : []),
    ];
}

/// What comes of a note in the task tree that says no status.
export const WITHOUT_STATUS = 'The task tree draws it as Backlog; list_tasks gives it no status.';

/// What comes of tags in a note under `.mory/`.
export const TAGS_IN_MORY = 'Its tags are in the tag tree and moried\'s tools, but text and semantic search leave .mory/ out.';

/// Describes a value from the frontmatter as it was written, whatever its type.
export function describeValue(value: unknown): string {
    if (typeof value === 'string') {
        return value;
    }
    if (value === undefined) {
        return '(missing)';
    }
    return JSON.stringify(value) ?? String(value);
}

// `verbose` hands each error the value it is about, for a message to quote, and `allErrors` names
// every property at fault rather than the first.
const ajv = new Ajv({ verbose: true, allErrors: true, allowUnionTypes: true });
const validateMetadata = ajv.compile(metadataSchema);

// Only `task-status` has its alternatives read, and those are each a `$ref`; others, such as
// `event-text`, are alternatives of type.
const definitions = metadataSchema.definitions as unknown as Record<string, { oneOf?: { $ref: string }[]; properties?: Record<string, { const?: string; examples?: unknown[] }> }>;

// Each status kind's own schema. A status is one of eight alternatives, told apart by `kind`, and
// Ajv reports how the value fails every one of them: a `done` missing `completed_at` came out as
// nine lines, most about other kinds. Checked against the one its kind names, it is one line.
const statusValidators = new Map((definitions['task-status'].oneOf ?? []).map(({ $ref }) => [
    definitions[$ref.slice('#/definitions/'.length)].properties?.kind?.const ?? '',
    ajv.compile({ definitions, $ref }),
]));

// Two of the examples a schema gives, to say its form by.
function suchAs(examples: unknown): string {
    return Array.isArray(examples) ? `, such as ${examples.slice(0, 2).join(' or ')}` : '';
}

// A message for a schema error, without the path it is at.
function schemaMessage(error: DefinedError): string {
    switch (error.keyword) {
        // A pattern is a regular expression no reader should have to parse, such as the alarm
        // grammar's: the value it refused says more.
        case 'pattern':
            return `is not in the form it should be${suchAs(error.parentSchema?.examples)}: "${describeValue(error.data)}"`;
        case 'additionalProperties':
            return `must not have ${error.params.additionalProperty}`;
        case 'enum':
            return `must be one of ${error.params.allowedValues.join(', ')}`;
        // Only keys that may not stand together are refused so.
        case 'not': {
            const { required } = error.schema as { required?: string[] };
            return required === undefined ? 'is invalid' : `must not have both ${required.join(' and ')}`;
        }
        default:
            return error.message ?? 'is invalid';
    }
}

function problemOf(error: DefinedError): MetadataProblem {
    const problem = { at: error.instancePath, message: schemaMessage(error) };
    switch (error.keyword) {
        case 'additionalProperties':
            return { ...problem, key: error.params.additionalProperty };
        case 'dependencies':
            return { ...problem, key: error.params.property };
        default:
            return problem;
    }
}

function isAtOrUnder(path: string, at: string): boolean {
    return path === at || path.startsWith(`${at}/`);
}

// Every path a path is at or under: `/tags/0`, `/tags` and the whole.
function pathsAbove(path: string): string[] {
    const paths: string[] = [];
    for (let end = path.length; end > 0; end = path.lastIndexOf('/', end - 1)) {
        paths.push(path.slice(0, end));
    }
    return [...paths, ''];
}

// The errors as a reader needs them, by path.
//
// Where a value may take one of several shapes, Ajv reports how it fails each: `tags: a` must be
// null, must be an array. Branches through a `$ref` cannot be traced back to their `oneOf` by schema
// path, so they are told apart by where they are: a type mismatch at the alternatives' own path is
// a shape the value did not take, and when some other error sits there or below, the value did take
// one and that error says what is wrong with it. When only type mismatches are left, they become
// one line naming the shapes. An `anyOf` of required keys becomes one line naming them. `known`
// are errors found apart from these, which count as being below an alternative as these do.
//
// The editor asks as its reader types, of a list as long as the note holds, so the errors are looked
// up by path rather than gone through again for each alternative.
function readableErrors(
    errors: readonly DefinedError[],
    known: readonly { at: string }[] = [],
): MetadataProblem[] {
    const dropped = new Set<DefinedError>();
    const added: MetadataProblem[] = [];
    const byPath = new Map<string, DefinedError[]>();
    // How many are at each path or below it, of those not dropped, those added and those known.
    const counts = new Map<string, number>();
    const count = (path: string, by: 1 | -1) => {
        for (const above of pathsAbove(path)) {
            counts.set(above, (counts.get(above) ?? 0) + by);
        }
    };
    const drop = (error: DefinedError) => {
        if (!dropped.has(error)) {
            dropped.add(error);
            count(error.instancePath, -1);
        }
    };
    const add = (at: string, message: string) => {
        added.push({ at, message });
        count(at, 1);
    };
    for (const error of errors) {
        const here = byPath.get(error.instancePath);
        if (here === undefined) {
            byPath.set(error.instancePath, [error]);
        }
        else {
            here.push(error);
        }
        count(error.instancePath, 1);
    }
    known.forEach(({ at }) => count(at, 1));
    for (const alternative of errors) {
        if (alternative.keyword !== 'oneOf' && alternative.keyword !== 'anyOf') {
            continue;
        }
        drop(alternative);
        const at = alternative.instancePath;
        // Two events come to the same `anyOf` in the schema, and each is told of its own.
        const here = byPath.get(at) ?? [];
        const branches = here.filter((error) => error.schemaPath.startsWith(`${alternative.schemaPath}/`));
        if (branches.length > 0 && branches.every((error) => error.keyword === 'required')) {
            branches.forEach(drop);
            const keys = branches.map((error) => (error.keyword === 'required' ? error.params.missingProperty : ''));
            add(at, `must have one of ${keys.join(', ')}`);
            continue;
        }
        const types = here.filter((error) => error.keyword === 'type');
        types.forEach(drop);
        // What an alternative within this one became counts as well, whichever was met first.
        const deeper = (counts.get(at) ?? 0) > 0;
        if (!deeper && types.length > 0) {
            const names = [...new Set(types.map((error) => (error.keyword === 'type' ? String(error.params.type) : '')))];
            // Null is how an empty value reads, which says nothing about what to write.
            const shapes = names.length > 1 ? names.filter((name) => name !== 'null') : names;
            add(at, `must be ${shapes.join(' or ')}`);
        }
    }
    return [
        ...errors.filter((error) => !dropped.has(error)).map(problemOf),
        ...added,
    ];
}

// A task's status checked against the schema its kind names, or `null` when there is no status to
// check: no task, or a task without one, which the whole schema reports as missing.
function statusErrors(metadata: unknown): MetadataProblem[] | null {
    const task = (metadata as Record<string, unknown>).task;
    if (typeof task !== 'object' || task === null || Array.isArray(task) || !Object.hasOwn(task, 'status')) {
        return null;
    }
    const status: unknown = (task as Record<string, unknown>).status;
    const at = '/task/status';
    if (typeof status !== 'object' || status === null || Array.isArray(status)) {
        return [{ at, message: 'must be a mapping with a kind' }];
    }
    const kind: unknown = (status as Record<string, unknown>).kind;
    const validate = typeof kind === 'string' ? statusValidators.get(kind) : undefined;
    if (validate === undefined) {
        return [{ at: `${at}/kind`, message: `must be one of ${[...statusValidators.keys()].join(', ')}` }];
    }
    if (validate(status)) {
        return [];
    }
    return readableErrors(validate.errors as DefinedError[]).map((error) => ({ ...error, at: at + error.at }));
}

// Each field type's own schema, told apart by `type` as a status is by its kind.
const fieldTypes = new Map((definitions['table-field'].oneOf ?? []).flatMap(({ $ref }) => {
    const properties = $ref === undefined ? undefined : definitions[$ref.slice('#/definitions/'.length)].properties;
    const type = properties?.type?.const;
    return type === undefined ? [] : [[type, { properties: properties!, validate: ajv.compile({ definitions, $ref }) }] as const];
}));
const validateOptions = ajv.compile({ definitions, $ref: '#/definitions/table-options' });
const validateComputed = ajv.compile({ definitions, $ref: '#/definitions/table-computed' });

const pointer = (key: string): string => key.replace(/~/g, '~0').replace(/\//g, '~1');

// Whether a column takes a default, which moried reads as the text of a cell whatever it is written
// as: what `field` and `Column::fault` in `backend/src/tables.rs` say, and an address as the row's
// form takes one.
function isDefaultRead(type: string, text: string, options: readonly string[] | null): boolean {
    return text.startsWith('=')
        ? (type === 'date' && text === '=today') || (type === 'datetime' && text === '=now')
        : isCellRead(type, text, options);
}

function isCellRead(type: string, text: string, options: readonly string[] | null): boolean {
    switch (type) {
        case 'integer':
            return /^-?[0-9]{1,16}$/.test(text);
        case 'number':
            return /^-?[0-9]+(?:\.[0-9]+)?$/.test(text) && text.replace('-', '').length <= 16;
        case 'date':
            return isPlanDate(text);
        case 'datetime':
            return text.length > 10 && isWrittenTaskDate(text);
        case 'checkbox':
            return text === 'true' || text === 'false';
        // One without options is told of those.
        case 'choice':
            return options === null || options.includes(text);
        case 'choices': {
            const parts = text.split(';');
            return new Set(parts).size === parts.length
                && parts.every((part) => part !== '' && part.trim() === part && (options === null || options.includes(part)));
        }
        case 'url':
            return /^https?:\/\/\S+$/i.test(text) && URL.canParse(text);
        case 'image':
            return isImageName(text) && !text.includes('\0');
        default:
            return !text.includes('\0');
    }
}

/// Whether a column, as its table's `fields` say it, is worked out.
export const isComputed = (field: unknown): boolean => (typeof field === 'string' && field.startsWith('=')) || (isMapping(field) && Object.hasOwn(field, 'formula'));

const typeOf = (field: unknown): unknown => (Array.isArray(field) ? 'choice' : isMapping(field) ? field.type : field);

/// Whether it may be added up, as far as its table's note says: what a formula comes to is moried's to
/// say.
export const isSummable = (field: unknown): boolean => isComputed(field) || ['integer', 'number'].includes(String(typeOf(field)));

/// Why the search finds no row by a column of the table, or `null` for one it does: `why_not` in
/// `backend/src/tables/searched.rs`.
export function unsearchable(field: unknown): string | null {
    if (isComputed(field)) {
        return 'names a column that is worked out, where a row is found by what it records';
    }
    switch (typeOf(field)) {
        case 'note':
            return 'names a column of notes, which are found by themselves';
        case 'image':
            return 'names a column of images, of which there is no more than the path to find';
        case 'checkbox':
            return 'names a checkbox, which holds no words to find';
        default:
            return null;
    }
}

// A column worked out. Whether its formula reads, and leads to numbers, moried says of the table: the
// formula is read there alone.
function computedErrors(field: unknown, at: string): MetadataProblem[] {
    const written = isMapping(field)
        ? Object.fromEntries(Object.entries(field).filter(([property, value]) => value !== null || !['unit', 'decimals'].includes(property)))
        : { formula: field };
    return validateComputed(written)
        ? []
        : readableErrors(validateComputed.errors as DefinedError[]).map((error) => ({ ...error, at: isMapping(field) ? at + error.at : at }));
}

// What the search, the views and the actions of a table say of its columns: that they are there, and take what is
// asked of them. `arrangement.rs` in `backend/src/tables/` says the same, and what of another table.
function arrangementErrors(table: Record<string, unknown>, fields: Record<string, unknown>): MetadataProblem[] {
    const problems: MetadataProblem[] = [];
    const entriesOf = (value: unknown) => (isMapping(value) ? Object.entries(value) : []);
    const listed = (value: unknown): unknown[] => (value === null || value === undefined || isMapping(value) ? [] : Array.isArray(value) ? value : [value]);
    const optionsOf = (field: unknown) => {
        const options = isMapping(field) ? field.options : field;
        return Array.isArray(options) ? options.map(String) : null;
    };
    // Of one that chooses among all the columns, which it is left out for: an empty list would read as none.
    const chosen = (value: unknown, at: string): void => {
        if (Array.isArray(value) && value.length === 0) {
            problems.push({ at, message: 'must name a column, or be left out for all of them' });
        }
    };
    const known = (name: unknown, at: string): boolean => {
        const isThere = Object.hasOwn(fields, String(name));
        if (!isThere) {
            problems.push({ at, message: `names no field of the table: "${describeValue(name)}"` });
        }
        return isThere;
    };
    const writable = (name: unknown, at: string): boolean => {
        if (!known(name, at)) {
            return false;
        }
        if (isComputed(fields[String(name)])) {
            problems.push({ at, message: `names a column that is worked out, so nothing is written there: "${describeValue(name)}"` });
            return false;
        }
        return true;
    };
    for (const [key, what] of [['views', 'view'], ['actions', 'action'], ['row_actions', 'row action']]) {
        for (const [name] of entriesOf(table[key]).filter(([name]) => name.trim() === '')) {
            problems.push({ at: `/table/${key}`, key: name, message: `has a ${what} without a name` });
        }
    }
    if (Array.isArray(table.search) && table.search.length === 0) {
        problems.push({ at: '/table/search', message: 'must name a column, or be left out for rows no search is to find' });
    }
    for (const name of listed(table.search).filter((one) => known(one, '/table/search'))) {
        const why = unsearchable(fields[String(name)]);
        if (why !== null) {
            problems.push({ at: '/table/search', message: `${why}: "${describeValue(name)}"` });
        }
    }
    for (const [name, view] of entriesOf(table.views).filter(([, view]) => isMapping(view)) as [string, Record<string, unknown>][]) {
        const at = `/table/views/${pointer(name)}`;
        if (isMapping(view.sort) && view.sort.by !== undefined && view.sort.by !== null) {
            known(view.sort.by, `${at}/sort/by`);
        }
        for (const key of ['group', 'sum', 'sort', 'columns']) {
            for (const column of listed(view[key])) {
                if (known(column, `${at}/${key}`) && key === 'sum' && !isSummable(fields[String(column)])) {
                    problems.push({ at: `${at}/${key}`, message: `names a column that holds no number to add up: "${describeValue(column)}"` });
                }
            }
        }
        chosen(view.columns, `${at}/columns`);
        const shown = listed(view.columns).map(String);
        for (const column of shown.length === 0 ? [] : listed(view.sum).filter((column) => Object.hasOwn(fields, String(column)) && !shown.includes(String(column)))) {
            problems.push({ at: `${at}/sum`, message: `adds up a column that is not among those shown, under columns: "${describeValue(column)}"` });
        }
        for (const [column, wanted] of entriesOf(view.where)) {
            const there = `${at}/where/${pointer(column)}`;
            const field = fields[column];
            if (!known(column, there)) {
                continue;
            }
            // A list of one is as that one alone.
            const values = listed(wanted);
            const [text] = values;
            if (typeof text === 'string' && values.length === 1 && text.startsWith('last ')
                && (isComputed(field) || ['date', 'datetime'].includes(String(typeOf(field))))) {
                if (lastDaysOf(text) === null) {
                    problems.push({ at: there, message: `must be a time such as last 10d or last 2w, not "${text}"` });
                }
                continue;
            }
            const never = isComputed(field) ? undefined : values.find((value) =>
                value !== null && value !== '' && typeof value !== 'object' && !isCellRead(String(typeOf(field)), String(value), optionsOf(field)));
            if (never !== undefined) {
                problems.push({ at: there, message: `asks for what its column does not take: "${describeValue(never)}"` });
            }
        }
    }
    for (const [key, name, action] of ['actions', 'row_actions'].flatMap((key) => entriesOf(table[key]).map(([name, action]) => [key, name, action] as const))) {
        // What another table has is moried's to look for.
        if (!isMapping(action)) {
            continue;
        }
        const at = `/table/${key}/${pointer(name)}`;
        const isInto = key === 'row_actions' && action.into !== undefined && action.into !== null;
        chosen(action.edit, `${at}/edit`);
        for (const column of isInto ? [] : listed(action.edit)) {
            writable(column, `${at}/edit`);
        }
        for (const [column, value] of entriesOf(action.set)) {
            const there = `${at}/set/${pointer(column)}`;
            const text = value === null ? '' : String(value);
            const isFormula = text.startsWith('=') && text !== '=today' && text !== '=now';
            if (isFormula && key === 'actions') {
                problems.push({ at: there, message: `must be a value, =today or =now, as the action is taken of no row, not "${text}"` });
            }
            else if (!isInto && writable(column, there) && !isFormula && text !== '' && typeof value !== 'object'
                && !isDefaultRead(String(typeOf(fields[column])), text, optionsOf(fields[column]))) {
                problems.push({ at: there, message: `is no value of its column: "${text}"` });
            }
        }
    }
    return problems;
}

/// How many days `last 10d` or `last 2w` goes back, or `null` for what is neither.
function lastDaysOf(text: string): number | null {
    const [, count, unit] = /^last\s+(\d{1,4})([dw])\s*$/.exec(text) ?? [];
    return count === undefined || Number(count) === 0 ? null : Number(count) * (unit === 'w' ? 7 : 1);
}

// The fields of a table, each checked against the schema its type names.
function fieldErrors(metadata: unknown): MetadataProblem[] {
    const { fields, key } = Object(Object(metadata).table) as { fields?: unknown; key?: unknown };
    if (!isMapping(fields)) {
        return [];
    }
    const problems = Object.entries(fields).flatMap(([name, field]): MetadataProblem[] => {
        const at = `/table/fields/${pointer(name)}`;
        if (name === '') {
            return [{ at: '/table/fields', key: '', message: 'has a field without a name' }];
        }
        if (isComputed(field)) {
            return computedErrors(field, at);
        }
        const type = typeOf(field);
        const known = typeof type === 'string' ? fieldTypes.get(type) : undefined;
        if (known === undefined) {
            const where = isMapping(field) && Object.hasOwn(field, 'type') ? `${at}/type` : at;
            return [{ at: where, message: isMapping(field) && field.type === undefined ? 'must have a type' : `must be one of ${[...fieldTypes.keys()].join(', ')}, or a formula beginning with =` }];
        }
        // A type alone is a mapping of nothing else, which says what a choice or a relation lacks. A key
        // left empty is not set, and the default is read by its text.
        const validate = Array.isArray(field) ? validateOptions : known.validate;
        const written = isMapping(field)
            ? Object.fromEntries(Object.entries(field).filter(([property, value]) => !Object.hasOwn(known.properties, property) || (value !== null && property !== 'default')))
            : Array.isArray(field) ? field : { type };
        const found = validate(written)
            ? []
            : readableErrors(validate.errors as DefinedError[]).map((error) => ({ ...error, at: isMapping(field) || Array.isArray(field) ? at + error.at : at }));
        const { default: value, options: listed } = (isMapping(field) ? field : { options: field }) as { default?: unknown; options?: unknown };
        const options = Array.isArray(listed) ? listed.map(String) : null;
        const twice = options?.find((option, index) => options.indexOf(option) !== index);
        if (twice !== undefined) {
            found.push({ at: isMapping(field) ? `${at}/options` : at, message: `must not hold "${twice}" twice` });
        }
        if (value !== undefined && value !== null && (typeof value === 'object' || !isDefaultRead(type as string, String(value), options))) {
            found.push({ at: `${at}/default`, message: `is no value of its type${suchAs(known.properties.default.examples)}: "${describeValue(value)}"` });
        }
        return found;
    });
    if (key !== undefined && key !== null && !Object.hasOwn(fields, String(key))) {
        problems.push({ at: '/table/key', message: `names no field of the table: "${describeValue(key)}"` });
    }
    else if (isComputed(fields[String(key)])) {
        problems.push({ at: '/table/key', message: `names a column that is worked out, where a row is named by one recorded: "${describeValue(key)}"` });
    }
    else if (key !== undefined && key !== null && typeOf(fields[String(key)]) === 'image') {
        problems.push({ at: '/table/key', message: `names a column of images, where a row is named by a text: "${describeValue(key)}"` });
    }
    else if (key !== undefined && key !== null && Object(fields[String(key)]).required === false) {
        problems.push({ at: `/table/fields/${pointer(String(key))}/required`, message: 'must not be false for the key of the table, which every row has' });
    }
    const all = Object.values(fields);
    if (all.length > 0 && all.every(isComputed)) {
        problems.push({ at: '/table/fields', message: 'must have a field to record, not only ones worked out' });
    }
    return [...problems, ...arrangementErrors((metadata as { table: Record<string, unknown> }).table, fields)];
}

function isLegacyTaskKey(error: DefinedError): boolean {
    if (error.keyword === 'additionalProperties' && error.instancePath === '/task') {
        return LEGACY_TASK_KEYS.includes(error.params.additionalProperty);
    }
    return error.instancePath === '/task/importance' && typeof error.data === 'number';
}

/// Every mistake the schema finds in a note's frontmatter, the older task model's keys aside.
export function metadataProblems(metadata: unknown): MetadataProblem[] {
    const fields = fieldErrors(metadata);
    if (validateMetadata(metadata)) {
        return fields;
    }
    // The older task model's keys are the task-model check's: the schema refuses them, but the app
    // still reads some, and one mistake is reported once.
    let errors = (validateMetadata.errors as DefinedError[]).filter((error) => !isLegacyTaskKey(error));
    // They are still why the task is refused, and the `oneOf` around it must not read as though
    // nothing below it were wrong.
    const legacy = (validateMetadata.errors as DefinedError[]).filter(isLegacyTaskKey).map((error) => ({ at: error.instancePath }));
    const status = statusErrors(metadata);
    if (status !== null) {
        errors = errors.filter((error) => !isAtOrUnder(error.instancePath, '/task/status'));
    }
    if (isMapping(Object(Object(metadata).table).fields)) {
        errors = errors.filter((error) => !error.instancePath.startsWith('/table/fields/'));
    }
    return [...readableErrors(errors, [...legacy, ...(status ?? []), ...fields]), ...(status ?? []), ...fields];
}

/// What the calendar says of an event it refuses something of, `property` and `value` as an
/// `EventError` gives them. A rule's error is a sentence of its own rather than the value at fault.
export function eventErrorMessage(property: string, value: unknown, eventName: string): string {
    return property === 'repeat'
        ? `The rule of "${eventName}": ${describeValue(value)}`
        : `Invalid ${property} "${describeValue(value)}" of "${eventName}"`;
}

/// Whether an error is of a series whose start cannot be read: it is met in the rule, but the start is
/// what to fix.
export function isUnusableStart(property: string, value: unknown): boolean {
    return property === 'repeat' && typeof value === 'string' && value.startsWith('Unusable start');
}

// The dates a task's urgency is worked out from, which `taskInstant` must read.
const TASK_DATE_KEYS = ['due_by', 'deadline', 'available_from'];

// Who reads a task date in the years 0 to 99 as one in the 1900s, which urgency reads as written:
// `Date` takes a year below 100 so, and `dayjs` reads through it. The task editor's date field reads
// any such value so, its offset set aside; the calendar and moried's alarms (`make_date`) one
// without an offset, as they read a due_by or deadline at all, and one with its offset as written.
// `null` for a date in a later year.
function centuryMisreadBy(key: string, value: string): string | null {
    const text = value.trim();
    const year = Number(text.slice(0, 4));
    if (!(year < 100)) {
        return null;
    }
    const offset = text.length > 10 && /(?:Z|[+-][0-9]{2}:[0-9]{2})$/i.test(text);
    const calendar = (key === 'due_by' || key === 'deadline')
        && readDatetime(value) !== null && isCalendarReadable(toWallClock(value));
    const asWritten = calendar && offset ? 'urgency, the calendar and moried\'s alarms read it so' : 'urgency reads it so';
    const misread = calendar && !offset ? 'the calendar, moried\'s alarms and the task editor read it' : 'the task editor reads it';
    return `${key} "${value}" is in the year ${year}: ${asWritten}, while ${misread} as ${1900 + year}.`;
}

/// A task's dates and estimate that some reader of them does not take, or takes for another.
export function unreadTaskValues(task: Readonly<Record<string, unknown>>): { key: string; message: string; isEstimate: boolean }[] {
    const unread: { key: string; message: string; isEstimate: boolean }[] = [];
    for (const key of TASK_DATE_KEYS) {
        const value = task[key];
        // Whether a value is read does not depend on the zone, only the instant it names.
        if (value === undefined || value === null) {
            continue;
        }
        if (taskInstant(value, 'UTC') === undefined) {
            unread.push({ key, message: `${key} "${describeValue(value)}" is not read.`, isEstimate: false });
            continue;
        }
        // `taskInstant` reads only text.
        const misread = centuryMisreadBy(key, value as string);
        if (misread !== null) {
            unread.push({ key, message: misread, isEstimate: false });
        }
    }
    // The schema's pattern takes any number of digits, where the readers stop at what JavaScript
    // holds exactly, so only the reader itself finds every one it refuses.
    if (task.estimate !== undefined && task.estimate !== null && estimateMinutes(task.estimate) === undefined) {
        unread.push({ key: 'estimate', message: `estimate "${describeValue(task.estimate)}" is not read.`, isEstimate: true });
    }
    return unread;
}
