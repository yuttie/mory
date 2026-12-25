// What is wrong in one note's frontmatter, and where in its text: what the health page would say of
// the note, for the editor to mark as it is written, and the keys nothing reads, which no other
// check looks for.

import YAML from 'yaml';

import type { ListEntry2 } from '@/api';
import { type EventCategories, eventsFromEntries, taskDatesFromEntries } from '@/events';
import { MORIED_SCALARS } from '@/frontmatter';
import type { FrontmatterNote } from '@/frontmatter-note';
import { type FrontmatterSpan, frontmatterSpan } from '@/frontmatter-place';
import { controlCharacters, unlistedKeys, unreadFence } from '@/frontmatter-unread';
import { TAGS_IN_MORY, WITHOUT_STATUS, eventErrorMessage, isUnusableStart, legacyTaskKeys, metadataProblems, unreadTaskValues } from '@/metadata-problems';
import { type MetadataPath, isMapping, keysOf, shapesAt, valueAt } from '@/metadata-shape';
import { type Present, daysAfter } from '@/present';
import { readDatetime } from '@/recurrence';
import { tagsOf } from '@/tags';
import { readStatus } from '@/task';
import { isTaskPath, taskUuidOf } from '@/task-forest';

export interface FrontmatterProblem {
    /// Its span in the note's text.
    from: number;
    to: number;
    /// The line it starts on, from 1.
    line: number;
    severity: 'error' | 'warning';
    message: string;
}

type Note = Pick<FrontmatterNote, 'path'> & Partial<FrontmatterNote>;

// What was last asked, and the answer. The editor and the list beside the note ask the same, and both
// ask at every pause in the typing, which is mostly below the frontmatter; a rule that never falls on
// a day takes some hundreds of milliseconds to be given up on.
let last: { head: string; note: Note; today: string; problems: FrontmatterProblem[] } | null = null;

/// Every mistake in the note's frontmatter, in the order they are written. A note without any has none,
/// unless its path makes it a task.
export function frontmatterProblems(text: string, note: Note, present: Present): FrontmatterProblem[] {
    const span = frontmatterSpan(text);
    // Up to the end of the line that closes it. What is not closed is told by the whole note, and in
    // no time.
    const end = span?.closed === true ? text.indexOf('\n', span.to) : -1;
    const head = end === -1 ? text : text.slice(0, end);
    if (last === null || last.head !== head || last.note !== note || last.today !== present.today) {
        const problems = span?.closed === true ? problemsIn(text, span, note, present) : problemsWithout(text, span, note);
        last = { head, note, today: present.today, problems };
    }
    return last.problems;
}

// The mistakes of a note no reader finds frontmatter in, or not every reader.
function problemsWithout(text: string, span: FrontmatterSpan | null, note: Note): FrontmatterProblem[] {
    const unread = unreadFence(text);
    if (unread !== null) {
        return finished(text, [{ ...unread, severity: 'error' }]);
    }
    // A rule drawn across the top of a note is no frontmatter, so only what looks like it is.
    if (span !== null && /^(?:tags|events|task|table):/m.test(text.slice(span.from, span.to))) {
        return finished(text, [{ from: 0, to: 3, severity: 'error', message: 'The frontmatter has no --- line to end it, so nothing reads it.' }]);
    }
    // There is no other place for it. A note with nothing in it has none, and may be one still loading.
    const firstLine = /\S.*/.exec(text);
    const missing = firstLine === null ? null : missingStatus(null, note);
    return missing === null ? [] : finished(text, [{
        from: firstLine!.index,
        to: firstLine!.index + firstLine![0].trimEnd().length,
        severity: 'warning',
        message: missing,
    }]);
}

// What is said of a note in the task tree without a task, or without a status in it: it is a task by
// its path alone. The schema asks for no `task:` in any note.
function missingStatus(metadata: unknown, note: Note): string | null {
    const status = note.path.endsWith('.md') && taskUuidOf(note.path) !== null ? readStatus(metadata) : {};
    return 'missing' in status ? `${status.missing} ${WITHOUT_STATUS}` : null;
}

function problemsIn(text: string, span: FrontmatterSpan, note: Note, present: Present): FrontmatterProblem[] {
    const source = text.slice(span.from, span.to);
    const found: Omit<FrontmatterProblem, 'line'>[] = [];
    // One mistake is said once, by whichever check comes to it first, so a place an earlier check marked
    // is left to it. Several mistakes one check finds at one place are each said: a canceled status is
    // missing both when and why.
    let check = 0;
    const nextCheck = () => {
        check += 1;
    };
    const marked = new Map<string, { check: number; messages: Set<string> }>();
    // `isAnother` is of a mistake known to be other than what an earlier check said there.
    const add = (severity: FrontmatterProblem['severity'], message: string, [from, to]: [number, number], isAnother = false) => {
        const place = `${from}-${to}`;
        const mark = marked.get(place) ?? { check, messages: new Set() };
        if ((mark.check === check || isAnother) && !mark.messages.has(message)) {
            marked.set(place, mark);
            mark.messages.add(message);
            found.push({ from: span.from + from, to: span.from + to, severity, message });
        }
    };

    const unread = unreadFence(text);
    if (unread !== null) {
        add('error', unread.message, [unread.from - span.from, unread.to - span.from]);
    }
    // As moried reads it, whose listing every view and the health page take a note's values from.
    const document = YAML.parseDocument(source, { prettyErrors: false, ...MORIED_SCALARS });
    // What follows a `...` is another document, and the `...` has been told of.
    const isEnded = unread !== null && text.startsWith('...', unread.from);
    const errors = document.errors.filter(({ code }) => code !== 'MULTIPLE_DOCS' || !isEnded);
    const letters = controlCharacters(source);
    if (errors.length > 0 || letters.length > 0) {
        for (const { message, from, to } of letters) {
            add('error', message, [from, to]);
        }
        for (const { message, pos: [from, to] } of errors) {
            add('error', message, wordAt(source, from, to));
        }
        return finished(text, found);
    }
    let metadata: unknown;
    try {
        metadata = document.toJS();
        // Refuses a value with no end, which no check below would come to the end of either.
        JSON.stringify(metadata);
    }
    catch (error) {
        // An alias that names nothing, or what it is inside of: the first of them, which is not said
        // where. Too many of them are at no one place.
        let { message } = error as Error;
        let place: [number, number] = [0, source.split('\n', 1)[0].length];
        YAML.visit(document, {
            Alias(_key, alias, above) {
                const named = alias.resolve(document);
                if (!alias.range || (named !== undefined && !above.includes(named))) {
                    return undefined;
                }
                place = [alias.range[0], alias.range[1]];
                if (named !== undefined) {
                    message = `*${alias.source} is inside what it names, so it has no end, and moried reads no frontmatter that holds one`;
                }
                return YAML.visit.BREAK;
            },
        });
        add('error', message, place);
        return finished(text, found);
    }
    // With nothing in it, it says nothing wrong, but a task's says no status either.
    metadata ??= {};
    if (!isMapping(metadata)) {
        add('error', 'The frontmatter must be a mapping: a key, a colon and its value on each line.', [0, source.trimEnd().length || 1]);
        return finished(text, found);
    }

    const at = new Places(document, source);
    for (const { pair, message, path } of unlistedKeys(document)) {
        add('error', message, at.keyOf(pair));
        // No reader of the listing meets what is under it.
        const holder = path === undefined ? undefined : valueAt(path.slice(0, -1), metadata);
        if (isMapping(holder)) {
            delete holder[String(path!.at(-1))];
        }
    }
    nextCheck();
    // The keys of each rule that the schema refuses something of.
    const refusedRules = new Map<string, Set<string>>();
    for (const { at: pointer, key, message } of metadataProblems(metadata)) {
        const path = pointer.split('/').slice(1).map((step) => step.replace(/~1/g, '/').replace(/~0/g, '~'));
        if (path[0] === 'events' && path[2] === 'repeat') {
            refusedRules.set(path[1], (refusedRules.get(path[1]) ?? new Set()).add(path[3] ?? key ?? ''));
        }
        const name = at.nameOf(path);
        add('error', name === undefined ? message : `${name}: ${message}`, key === undefined ? at.valueAt(path) : at.keyAt([...path, key]));
    }
    nextCheck();
    if (isMapping(metadata.task)) {
        for (const key of legacyTaskKeys(metadata.task)) {
            add('warning', `${key === 'importance' ? 'importance as a number' : key} is what the older task model stored.`, at.keyAt(['task', key]));
        }
        for (const { key, message } of unreadTaskValues(metadata.task)) {
            add('error', message, at.valueAt(['task', key]));
        }
    }
    else {
        // One that is no mapping the schema has refused.
        const missing = missingStatus(metadata, note);
        if (missing !== null) {
            add('warning', missing, Object.hasOwn(metadata, 'task') ? at.keyAt(['task']) : [-span.from, 3 - span.from]);
        }
    }
    if (note.path.startsWith('.mory/') && tagsOf(metadata as ListEntry2['metadata']).length > 0) {
        add('warning', TAGS_IN_MORY, at.keyAt(['tags']));
    }
    const entry = { path: note.path, size: 0, mime_type: 'text/markdown', metadata, title: 'this task', time: '' } as ListEntry2;
    // The span of days the health page checks a series over.
    const days = { from: daysAfter(present.today, -365), to: daysAfter(present.today, 365) };
    const refusals = [
        ...eventsFromEntries([entry], days, note).errors.map((error) => ({ error, isTask: false })),
        ...taskDatesFromEntries([entry], days, note).errors.map((error) => ({ error, isTask: true })),
    ];
    // Whether the calendar says as much of a rule without the keys the schema refuses, and so of a
    // mistake of its own. A rule without its `freq` is none to ask about.
    const saysWithout = (refused: ReadonlySet<string>, name: string, said: unknown): boolean => {
        const event = isMapping(metadata) && isMapping(metadata.events) ? metadata.events[name] : undefined;
        if (!isMapping(event) || !isMapping(event.repeat) || !Object.hasOwn(event.repeat, 'freq') || refused.has('freq')) {
            return false;
        }
        const { repeat } = event;
        // Of `until` and `count`, which may not stand together, either alone would do.
        const isBoundedTwice = Object.hasOwn(repeat, 'until') && Object.hasOwn(repeat, 'count');
        const rest = Object.fromEntries(Object.entries(repeat).filter(([key]) => !refused.has(key) && !(isBoundedTwice && key === 'count')));
        const without = { ...entry, metadata: { events: { [name]: { start: event.start, repeat: rest } } } } as unknown as ListEntry2;
        return eventsFromEntries([without], days).errors.some(([property, value]) => property === 'repeat' && value === said);
    };
    nextCheck();
    // A series meets one mistake again at each of its occurrences, and every place that holds it is
    // marked the first time.
    const met = new Set<string>();
    for (const { error: [property, value, name], isTask } of refusals) {
        const refusal = JSON.stringify([isTask, property, name, identityOf(value)]);
        if (met.has(refusal)) {
            continue;
        }
        met.add(refusal);
        const isStart = isUnusableStart(property, value);
        // Said already, in the schema's words: what is missing, and what it refuses of a rule. It has
        // nothing to say of a list with no occurrence in it.
        const isEmpty = value === undefined && !isTask && listsNothing(metadata.events, name);
        const refused = property === 'repeat' && !isStart ? refusedRules.get(name) : undefined;
        if ((value === undefined && !isEmpty) || (refused !== undefined && !saysWithout(refused, name, value))) {
            continue;
        }
        let places: [number, number][];
        if (isTask) {
            // Of an alarm it is not said which of the two dates it is for.
            places = property === 'alarms' ? at.holding(['task', 'alarms'], ['due_by', 'deadline'], value) : [at.valueAt(['task', property])];
        }
        else if (isEmpty) {
            places = [at.keyAt(['events', name])];
        }
        else {
            places = isStart ? [at.valueAt(['events', name, 'start'])] : at.holding(['events', name], [property], value);
        }
        // Read, as the calendar reads it, and naming nothing.
        const isUnmet = (property === 'exclusions' || property === 'at') && readDatetime(value) !== null;
        for (const place of places) {
            add('error', isUnmet
                ? `The rule of "${name}" has no occurrence at "${value}"`
                : eventErrorMessage(property, value, name) + hintFor(isStart ? 'start' : property, value, note), place, refused !== undefined);
        }
    }
    nextCheck();
    for (const { path, message } of unknownKeys(metadata, note.path)) {
        add('warning', message, at.keyAt(path));
    }
    return finished(text, found);
}

// Whether an event gives its occurrences in a list alone, and the list is empty.
function listsNothing(events: unknown, name: string): boolean {
    const event = isMapping(events) ? events[name] : undefined;
    const lists = isMapping(event) ? [event.instances, event.times].filter((list) => list !== undefined) : [];
    return lists.length > 0 && lists.every((list) => Array.isArray(list) && list.length === 0);
}

// Where the text is not YAML. A mistake is often at a single letter, or at none, which would mark next
// to nothing, so the word there is marked. What is never closed, a bracket or a quote, is found only at
// the end, past the text it is in, whose last word is marked rather than the fence after it.
function wordAt(source: string, from: number, to: number): [number, number] {
    const word = /^[^\s:,[\]{}]*/.exec(source.slice(from))![0];
    const end = Math.max(from + word.length, Math.min(to, source.length));
    if (end > from) {
        return [from, end];
    }
    const before = source.slice(0, from).trimEnd();
    return [before.length - /\S*$/.exec(before)![0].length, before.length];
}

function finished(text: string, found: readonly Omit<FrontmatterProblem, 'line'>[]): FrontmatterProblem[] {
    let line = 1;
    let counted = 0;
    return [...found].sort((a, b) => a.from - b.from).map((problem) => {
        line += text.slice(counted, problem.from).split('\n').length - 1;
        counted = problem.from;
        return { ...problem, line };
    });
}

// A value as a text of its own, which two values share only where they are the same. JSON alone writes
// an infinite number as `null`.
function identityOf(value: unknown): string {
    return typeof value === 'object' && value !== null ? JSON.stringify(value) : `${typeof value} ${String(value)}`;
}

// What to write instead of a value the calendar refuses, where there is something to say.
function hintFor(property: string, value: unknown, { categories }: { categories?: EventCategories }): string {
    if (property === 'category') {
        const nearest = nearestOf(String(value), new Set(categories?.keys()));
        return nearest === undefined ? '' : `. Did you mean ${nearest}?`;
    }
    const spelt = property === 'end' ? 'end' : ['start', 'at', 'exclusions', 'due_by', 'deadline'].includes(property) ? 'start' : undefined;
    const examples = spelt === undefined ? [] : shapesAt(['events', '', spelt], null).flatMap(({ schema }) => schema.examples ?? []);
    return examples.length === 0 ? '' : `. Write it as ${examples.slice(0, -1).join(', ')} or ${examples.at(-1)}`;
}

// Where one step of a path into a document is written.
interface Written {
    key: unknown;
    value: unknown;
    /// The key as the path names it; absent for an item of a list, which has none of its own.
    name?: string;
    /// The dash of an item, which is all there is of an empty one.
    dash?: [number, number];
    /// What it is in.
    above?: Written;
}

// Where the keys and values of a document are written, as spans of its source.
class Places {
    // By the mapping and the key's name, and by what was asked of `holding`: a note may list
    // thousands of occurrences, each with its mistake.
    private readonly pairs = new Map<YAML.YAMLMap, Map<string, YAML.Pair>>();
    private readonly held = new Map<string, Map<string, [number, number][]>>();

    constructor(private readonly document: YAML.Document, private readonly source: string) {}

    private pairIn(node: YAML.YAMLMap, name: string): YAML.Pair | undefined {
        let pairs = this.pairs.get(node);
        if (pairs === undefined) {
            pairs = new Map();
            for (const pair of node.items) {
                // A null key is an empty text to JavaScript.
                const key = String(YAML.isScalar(pair.key) ? pair.key.value ?? '' : pair.key);
                if (!pairs.has(key)) {
                    pairs.set(key, pair);
                }
            }
            this.pairs.set(node, pairs);
        }
        return pairs.get(name);
    }

    private pairAt(path: readonly string[]): Written {
        let found: Written = { key: null, value: this.document.contents };
        for (const step of path) {
            const node = YAML.isAlias(found.value) ? found.value.resolve(this.document) : found.value;
            if (YAML.isMap(node)) {
                const pair = this.pairIn(node, step);
                if (pair === undefined) {
                    return found;
                }
                found = { key: pair.key, value: pair.value, name: step, above: found };
            }
            else if (YAML.isSeq(node) && node.items[Number(step)] !== undefined) {
                // An item has no key of its own, and is known by its first one.
                const item = node.items[Number(step)];
                const range = YAML.isNode(item) ? item.range : null;
                const dash = range && node.flow !== true ? this.source.lastIndexOf('-', range[0] - 1) : -1;
                found = {
                    key: YAML.isMap(item) ? item.items[0]?.key ?? null : null,
                    value: item,
                    dash: dash === -1 ? undefined : [dash, dash + 1],
                    above: found,
                };
            }
            else {
                return found;
            }
        }
        return found;
    }

    // The nearest key or value of its own a pair has: a value in full where it is one text, as a
    // whole mapping or list would mark every line of it.
    private span({ key, value, dash, above }: Written, isKey = false): [number, number] {
        for (const node of isKey ? [key, value] : [YAML.isScalar(value) || YAML.isAlias(value) ? value : null, key, value]) {
            const range = YAML.isNode(node) ? node.range : null;
            // Its first line, of a text of several. A text may be a full-width space alone, which is a
            // letter to YAML and shows no mark.
            const line = range ? this.source.slice(range[0], range[1]).split('\n', 1)[0].trimEnd() : '';
            if (range && line !== '') {
                return [range[0], range[0] + line.length];
            }
        }
        return dash ?? (above === undefined ? [0, 0] : this.span(above, true));
    }

    /// The nearest key on a path, from its end: `alarms` for one of a list of them.
    nameOf(path: readonly string[]): string | undefined {
        let found: Written | undefined = this.pairAt(path);
        while (found !== undefined && found.name === undefined) {
            found = found.above;
        }
        return found?.name;
    }

    /// The key of a pair, its value where the key is empty, or the colon where both are.
    keyOf({ key, value }: YAML.Pair): [number, number] {
        const at = YAML.isNode(key) && key.range ? key.range[0] : 0;
        return this.span({ key, value, dash: [at, at + 1] }, true);
    }

    /// The key a path ends with, or the nearest above it that is written.
    keyAt(path: readonly string[]): [number, number] {
        return this.span(this.pairAt(path), true);
    }

    /// The value at a path, or its key where it is empty, a mapping or a list.
    valueAt(path: readonly string[]): [number, number] {
        return this.span(this.pairAt(path));
    }

    /// Each place under `path` where one of `properties` holds `value`, alone or in a list; the key
    /// `path` ends with where there is none, as for a value inherited through an alias.
    holding(path: readonly string[], properties: readonly string[], value: unknown): [number, number][] {
        const root = this.pairAt(path);
        const asked = JSON.stringify([path, properties]);
        let held = this.held.get(asked);
        if (held === undefined) {
            held = this.valuesUnder(root.value, properties);
            this.held.set(asked, held);
        }
        return held.get(properties.includes('repeat') ? A_RULE : identityOf(value)) ?? [this.span(root, true)];
    }

    // Where each value that one of `properties` holds is, and each item of a list one holds.
    private valuesUnder(root: unknown, properties: readonly string[]): Map<string, [number, number][]> {
        const held = new Map<string, [number, number][]>();
        const add = (identity: string, place: [number, number]) => {
            const places = held.get(identity);
            if (places === undefined) {
                held.set(identity, [place]);
            }
            else {
                places.push(place);
            }
        };
        const identify = (node: unknown) => identityOf(YAML.isNode(node) ? node.toJS(this.document) : node);
        const visit = (node: unknown): void => {
            if (YAML.isMap(node)) {
                for (const pair of node.items) {
                    if (YAML.isScalar(pair.key) && properties.includes(String(pair.key.value))) {
                        const { key, value } = pair;
                        if (key.value === 'repeat') {
                            add(A_RULE, this.span(pair, true));
                        }
                        else {
                            add(identify(value), this.span(pair));
                            if (YAML.isSeq(value)) {
                                value.items.forEach((item) => add(identify(item), this.span({ key, value: item })));
                            }
                        }
                    }
                    visit(pair.value);
                }
            }
            else if (YAML.isSeq(node)) {
                node.items.forEach(visit);
            }
        };
        visit(root);
        return held;
    }
}

// What is said of a rule is a sentence, and about the whole of it rather than a value it holds.
const A_RULE = 'repeat';

// Keys other apps give a note at its top, which are nearly mory's by their letters alone: `title` is two
// from `table`.
const KEYS_OF_OTHERS = new Set(['title']);

// The keys of mappings the schema describes that it does not know, and leaves be: `categori`. At the
// top a note may hold keys of its reader's own, so only one that is nearly a key of mory's is told.
// What it is nearly is one the editor would offer there: `created_at` is moried's to write, and `task`
// means nothing in a note outside the task tree.
function unknownKeys(metadata: unknown, notePath: string): { path: string[]; message: string }[] {
    const unknown: { path: string[]; message: string }[] = [];
    const visit = (value: unknown, path: MetadataPath): void => {
        if (Array.isArray(value)) {
            value.forEach((item, index) => visit(item, [...path, index]));
            return;
        }
        if (!isMapping(value)) {
            return;
        }
        const shapes = shapesAt(path, metadata);
        const known = new Set(shapes.flatMap(({ schema }) => Object.keys(schema.properties ?? {})));
        const isOpen = known.size > 0 && !shapes.some(({ schema }) => schema.additionalProperties !== undefined);
        const strangers = isOpen ? Object.keys(value).filter((key) => !known.has(key)) : [];
        if (strangers.length > 0) {
            const offered = keysOf(shapes, value).map(({ key }) => key)
                .filter((key) => path.length > 0 || key !== 'task' || isTaskPath(notePath));
            const missing = new Set(offered.filter((key) => !Object.hasOwn(value, key)));
            for (const key of strangers) {
                // One the mapping holds already is not what was meant.
                const meant = nearestOf(key, missing);
                if (path.length > 0 || (!KEYS_OF_OTHERS.has(key.toLowerCase()) && nearestOf(key, new Set(offered)) !== undefined)) {
                    unknown.push({
                        path: [...path, key].map(String),
                        message: `${key} is no key mory reads here.${meant === undefined ? '' : ` Did you mean ${meant}?`}`,
                    });
                }
            }
        }
        for (const [key, item] of Object.entries(value)) {
            visit(item, [...path, key]);
        }
    };
    visit(metadata, []);
    return unknown;
}

// The known key a misspelt one is within two letters of, and nearer to than it is to nothing.
function nearestOf(key: string, known: ReadonlySet<string>): string | undefined {
    const [nearest] = [...known]
        .map((other) => ({ other, distance: editDistance(key.toLowerCase(), other) }))
        .filter(({ other, distance }) => distance <= 2 && distance * 2 < other.length)
        .sort((a, b) => a.distance - b.distance);
    return nearest?.other;
}

function editDistance(a: string, b: string): number {
    let row = Array.from({ length: b.length + 1 }, (_, index) => index);
    for (let i = 1; i <= a.length; i++) {
        const next = [i];
        for (let j = 1; j <= b.length; j++) {
            next.push(Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1)));
        }
        row = next;
    }
    return row[b.length];
}
