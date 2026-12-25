// What the panel beside a note says of its frontmatter: how to write what the cursor is at, the keys
// that may stand there, and examples to put in.

import { type FrontmatterExample, eventExamples, eventNames, eventPathOf, occurrenceExamples, ruleExamples, TABLE_EXAMPLE, tableExamplesAt } from '@/frontmatter-examples';
import { frontmatterSpan, placeAt, valuesOf } from '@/frontmatter-place';
import { type MetadataPath, type MetadataShape, isKeyed, isMapping, itemShapes, keysOf, shapesAt, valueAt } from '@/metadata-shape';
import type { Present } from '@/present';
import { isTaskPath } from '@/task-forest';

export interface HelpKey {
    key: string;
    required: boolean;
    description?: string;
    /// Values it may have, as they are written: all of them where there are only so many.
    forms: string[];
    /// Where its own keys are, when its value is a mapping, or a list of them.
    opens: MetadataPath | null;
}

export interface HelpExample extends FrontmatterExample {
    /// The mapping its keys go in, or `null` where the note has none for it.
    into: string[] | null;
}

export interface FrontmatterHelp {
    /// The key the cursor is at.
    current: HelpKey | null;
    keys: HelpKey[];
    examples: HelpExample[];
}

// Stands for an event's name where the note has no event.
const SOME_EVENT = '…';

/// What a note's frontmatter holds, as far as it reads.
export function metadataOf(text: string): unknown {
    const span = frontmatterSpan(text);
    return span === null ? null : valuesOf(text.slice(span.from, span.to));
}

/// The mapping the cursor is in, which is what its reader is helped with, and the key of it the
/// cursor is at: the frontmatter as a whole for a cursor that is not in it.
export function scopeAt(text: string, offset: number | null): { scope: MetadataPath; key: string | null } {
    // Between two texts, as after the bracket that closes a list, it is at what its line starts with.
    const place = offset === null ? null : placeAt(text, besideText(text, offset)) ?? placeAt(text, lineTextAt(text, offset));
    if (place === null) {
        return { scope: [], key: null };
    }
    let { path } = place;
    let key = place.at === 'key' ? text.slice(place.from, place.to) : null;
    // Up from a value, or an item of a list of them, to the mapping whose key it is.
    while (path.length > 0 && !shapesAt(path, place.metadata).some(({ schema }) => schema.type === 'object')) {
        const at = path.findLastIndex((step) => typeof step === 'string');
        key = String(path[at]);
        path = path.slice(0, at);
    }
    return { scope: path, key };
}

// Where the text of the line an offset is on starts.
function lineTextAt(text: string, offset: number): number {
    const indentation = /(?:[ ]|- )*/y;
    indentation.lastIndex = text.lastIndexOf('\n', offset - 1) + 1;
    return indentation.lastIndex + indentation.exec(text)![0].length;
}

// The offset within or against a text of its line, for one that is not: in the indentation of a line,
// which would be a place in a mapping further out, and past the colon of a key, where a text would be
// one with the key.
function besideText(text: string, offset: number): number {
    const start = lineTextAt(text, offset);
    const next = (at: number) => text[at] ?? '\n';
    if (offset < start && next(start) !== '\n') {
        return start;
    }
    return text[offset - 1] === ':' && /\s/.test(next(offset)) ? offset - 1 : offset;
}

/// What to say of the mapping at `scope` in the note at `path`, whose frontmatter holds `metadata`.
export function helpFor(scope: MetadataPath, key: string | null, metadata: unknown, path: string, present: Present): FrontmatterHelp {
    const mapping = mappingUnder(scope, metadata);
    const keys = mapping === null ? [] : keysAt(mapping, metadata).filter((one) => mapping.length > 0 || one.key !== 'task' || isTaskPath(path));
    return {
        current: mapping?.length === scope.length ? keys.find((one) => one.key === key) ?? null : null,
        keys,
        examples: examplesFor(scope, metadata, path, present),
    };
}

// The mapping with keys of its own at a path or just under it: an event under `events`, an occurrence
// in `instances`. The first there is, or one that might be.
function mappingUnder(path: MetadataPath, metadata: unknown): MetadataPath | null {
    const shapes = shapesAt(path, metadata);
    if (shapes.some(isKeyed)) {
        return path;
    }
    if (shapes.some(({ schema }) => schema.type === 'array')) {
        return mappingUnder([...path, 0], metadata);
    }
    if (shapes.some(({ schema }) => typeof schema.additionalProperties === 'object')) {
        const value = valueAt(path, metadata);
        return mappingUnder([...path, (isMapping(value) ? Object.keys(value)[0] : undefined) ?? SOME_EVENT], metadata);
    }
    return null;
}

function keysAt(path: MetadataPath, metadata: unknown): HelpKey[] {
    // As though it held nothing, so that a key already there is explained as well as one that is not.
    return keysOf(shapesAt(path, metadata), undefined).map(({ key, shapes, description, required }) => {
        const constants = shapesAt([...path, key], undefined).filter(({ schema }) => schema.const !== undefined);
        return {
            key,
            required,
            // Each of several constants says its own, and the first one's is not the key's.
            description: constants.length > 1 ? undefined : description,
            forms: formsOf(constants.length > 1 ? constants : shapes),
            opens: mappingUnder([...path, key], metadata),
        };
    });
}

const MAX_EXAMPLES = 4;

function formsOf(shapes: readonly MetadataShape[]): string[] {
    const forms = shapes.flatMap((shape): string[] => {
        const { schema } = shape;
        if (schema.const !== undefined) {
            return [String(schema.const)];
        }
        if (schema.enum !== undefined) {
            return schema.enum.map(String);
        }
        if (schema.type === 'boolean') {
            return ['true', 'false'];
        }
        // One that may also be written alone shows its items so.
        const items = shapes.length === 1 && schema.examples === undefined
            ? formsOf(itemShapes(shape)).slice(0, 1).map((item) => `[${item}]`)
            : [];
        return [...(schema.examples ?? []).slice(0, MAX_EXAMPLES).map((example) => (Array.isArray(example) ? `[${example.join(', ')}]` : String(example))), ...items];
    });
    return [...new Set(forms)];
}

function examplesFor(scope: MetadataPath, metadata: unknown, path: string, present: Present): HelpExample[] {
    const event = eventPathOf(scope);
    if (event !== null) {
        const detail = valueAt(event, metadata);
        const into = isMapping(detail) ? event : null;
        const start = isMapping(detail) ? detail.start : undefined;
        return [...ruleExamples(start, present), ...occurrenceExamples(detail, present)].map((example) => ({ ...example, into }));
    }
    const events = eventExamples(present, eventNames(metadata)).map((example) => ({ ...example, into: ['events'] }));
    if (scope[0] === 'events') {
        return events;
    }
    if (scope[0] === 'table') {
        const isTable = isMapping(valueAt(['table'], metadata));
        // Under one of what a table names, those of its kind; elsewhere its columns.
        const key = ['views', 'actions', 'row_actions'].includes(String(scope[1])) ? String(scope[1]) : 'fields';
        const held = valueAt(['table', key], metadata);
        return tableExamplesAt(key, isMapping(held) ? Object.keys(held) : []).map((example) => ({ ...example, into: isTable ? ['table', key] : null }));
    }
    if (scope.length > 0) {
        return [];
    }
    return [
        { title: 'Tags', body: 'tags:\n\t- ${tag}', into: [] },
        ...(isTaskPath(path) ? [{ title: 'A task', body: 'task:\n\tstatus:\n\t\tkind: ${todo}', into: [] }] : []),
        ...events,
        ...(isMapping(valueAt(['table'], metadata)) ? [] : [{ ...TABLE_EXAMPLE, into: [] }]),
    ];
}
