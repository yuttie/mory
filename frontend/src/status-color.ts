// The colour of each task status, for everything that draws one, and the `status_colors:` block of
// `.mory/tasks.yaml` that sets them.

import materialColors from 'vuetify/util/colors';
import YAML from 'yaml';

import { parseEventColor } from '@/event-color';
import { columnOf, hasKey, sameValue, splice } from '@/frontmatter';
import { STATUS_KINDS, type StatusKind } from '@/task';
import { isMapping, openTasksYaml, trimmedEnd, valueOf, wholeLines, writeBlock } from '@/tasks-yaml';

// What a status is drawn in where `.mory/tasks.yaml` sets nothing.
export const DEFAULT_STATUS_COLOR: Record<StatusKind, string> = {
    // A paler To do: the same work, not yet committed to.
    backlog: materialColors.blueGrey.lighten4,
    todo: materialColors.blueGrey.base,
    in_progress: materialColors.blue.base,
    waiting: materialColors.amber.base,
    blocked: materialColors.pink.base,
    on_hold: materialColors.indigo.base,
    done: materialColors.green.base,
    canceled: materialColors.shades.black,
};

// Colours by status: as `.mory/tasks.yaml` writes them where read from the file, and as CSS where
// resolved for drawing. A status left out takes its default.
export type StatusColors = Partial<Record<StatusKind, string>>;

/// The colour of a status, or `undefined` when `kind` is none. A task whose note gives no kind is in
/// the backlog, as the Status view files it and the editor opens it, and is drawn so.
///
/// Takes what the note said rather than a `StatusKind`: frontmatter is whatever the file holds, and
/// a lookup by an unchecked key would find `toString` and the rest of an object's prototype.
export function statusColor(kind: unknown, configured: StatusColors = {}): string | undefined {
    const status = kind ?? 'backlog';
    if (!isStatusKind(status)) {
        return undefined;
    }
    return configured[status] ?? DEFAULT_STATUS_COLOR[status];
}

/// A card's ground for a status: its colour, faint over the theme's surface, so that the text and
/// the date cues drawn in their own colours stay legible. Opaque, so a card drawn inside another of
/// the same status shows no seam.
export function statusGround(kind: unknown, configured: StatusColors = {}): string | undefined {
    const color = statusColor(kind, configured);
    return color === undefined ? undefined : `color-mix(in srgb, ${color} 12%, rgb(var(--v-theme-surface)))`;
}

/// The colour a status's colour names, read as the calendar reads one, so a palette name such as
/// `light-green` is as good as `#8bc34a`; or `null` when it names none, or one that can be seen
/// through. A card's ground is mixed from it and must stay opaque, or the page would show through
/// it, and through a card drawn on another, twice.
export function parseStatusColor(value: unknown): ReturnType<typeof parseEventColor> {
    const color = parseEventColor(value);
    return color !== null && color.alpha() === 1 ? color : null;
}

/// The `status_colors:` a parsed `.mory/tasks.yaml` sets, as written, with what is wrong with any it
/// had to drop. A colour is read by `parseStatusColor`; an empty one means the default, as in the
/// calendar's settings.
///
/// A file that is not a mapping, or that still holds legacy task data, sets no colours, and says so
/// through `readTaskSettings` rather than twice.
export function readStatusColors(value: unknown): { colors: StatusColors; problems: string[] } {
    const colors: StatusColors = {};
    const problems: string[] = [];
    if (typeof value !== 'object' || value === null || Array.isArray(value) || 'tasks' in value) {
        return { colors, problems };
    }
    const block = (value as Record<string, unknown>).status_colors;
    if (block === undefined || block === null) {
        return { colors, problems };
    }
    if (typeof block !== 'object' || Array.isArray(block)) {
        return { colors, problems: ['status_colors must be a mapping.'] };
    }
    for (const [kind, color] of Object.entries(block)) {
        if (!isStatusKind(kind)) {
            problems.push(`Unknown status ${kind} in status_colors.`);
        }
        else if (color === null || (typeof color === 'string' && color.trim() === '')) {
            continue;
        }
        else if (typeof color !== 'string' || parseStatusColor(color.trim()) === null) {
            problems.push(`Invalid colour for status ${kind}.`);
        }
        else {
            colors[kind] = color.trim();
        }
    }
    return { colors, problems };
}

/// The colours as CSS, ready to draw: `light-green` is the palette's, not something CSS knows.
export function resolveStatusColors(colors: StatusColors): StatusColors {
    const resolved: StatusColors = {};
    for (const kind of STATUS_KINDS) {
        const color = parseStatusColor(colors[kind]);
        if (color !== null) {
            resolved[kind] = color.rgb().string();
        }
    }
    return resolved;
}

// A change to the colours: a colour to set, or `null` for the default again. A status left out is
// left as the file has it.
export type StatusColorEdits = Partial<Record<StatusKind, string | null>>;

/// `.mory/tasks.yaml` with `edits` made to its `status_colors:`, every other byte left alone: the
/// file is written by hand, comments and all, and only the entries edited are this view's to
/// change. An entry is changed where it is, keeping a comment after it; a new one goes after the
/// last, or into a new block after the other settings; with no entries left, the block goes, with
/// whatever comments it held.
///
/// Throws, writing nothing, on a file this cannot read or edit, or when the result would mean
/// anything other than the original with these edits.
export function writeStatusColors(source: string, edits: StatusColorEdits): string {
    const file = openTasksYaml(source);
    const before = file.value;
    const old = before.status_colors;
    const colors: Record<string, unknown> = isMapping(old) ? { ...old } : {};
    const kinds = STATUS_KINDS.filter((kind) => edits[kind] !== undefined);
    for (const kind of kinds) {
        if (edits[kind] === null) {
            delete colors[kind];
        }
        else {
            colors[kind] = edits[kind];
        }
    }
    const expected = { ...before };
    delete expected.status_colors;
    if (Object.keys(colors).length > 0) {
        expected.status_colors = colors;
    }
    if (sameValue(before, expected)) {
        return source;
    }

    const block = file.root?.items.find((item) => hasKey(item, 'status_colors'))?.value;
    const edited = YAML.isMap(block) && !block.flow && Object.keys(colors).length > 0 && block.items.every((item) => YAML.isScalar(item.key) && item.key.range)
        ? editEntries(file.text, block, kinds.map((kind) => [kind, edits[kind] as string | null]), file.eol)
        : writeBlock(file, 'status_colors', Object.keys(colors).length > 0 ? colors : undefined);
    if (!sameValue(valueOf(YAML.parseDocument(edited)), expected)) {
        throw new Error('It is written in a way this cannot edit in place; change status_colors: in it by hand.');
    }
    return file.bom + edited;
}

// Each edit made to the entry it is about: changed on its own line, its line removed, or a line
// added after the last entry, at the entries' indentation.
function editEntries(text: string, block: YAML.YAMLMap, edits: [StatusKind, string | null][], eol: string): string {
    const items = block.items as YAML.Pair<YAML.Scalar, unknown>[];
    const column = columnOf(text, items[0].key.range![0]);
    const splices: { from: number; to: number; text: string }[] = [];
    const added: string[] = [];
    for (const [kind, color] of edits) {
        const item = items.find((candidate) => hasKey(candidate, kind));
        if (item === undefined) {
            if (color !== null) {
                added.push(' '.repeat(column) + entry(kind, color));
            }
        }
        else if (color === null) {
            splices.push({ ...wholeLines(text, item.key.range![0], endOf(text, item)), text: '' });
        }
        else {
            // From the key, so an entry with no value, or one that is no colour, is written afresh.
            splices.push({ from: item.key.range![0], to: endOf(text, item), text: entry(kind, color) });
        }
    }
    if (added.length > 0) {
        const lineEnd = text.indexOf('\n', endOf(text, items[items.length - 1]));
        splices.push(lineEnd === -1
            ? { from: text.length, to: text.length, text: added.map((line) => eol + line).join('') }
            : { from: lineEnd + 1, to: lineEnd + 1, text: added.map((line) => line + eol).join('') });
    }
    // From the end, so each splice leaves the offsets of those before it where they were.
    return splices
        .sort((a, b) => b.from - a.from)
        .reduce((result, edit) => splice(result, edit.from, edit.to, edit.text), text);
}

// `kind: colour`, the colour quoted where YAML needs it to be, as `"#ff0000"` does.
function entry(kind: StatusKind, color: string): string {
    return `${kind}: ${YAML.stringify(color, { lineWidth: 0 }).trimEnd()}`;
}

// Where an entry's value ends, before any comment or line break after it.
function endOf(text: string, item: YAML.Pair<YAML.Scalar, unknown>): number {
    const value = YAML.isNode(item.value) && item.value.range ? item.value.range[1] : item.key.range![1];
    return trimmedEnd(text, item.key.range![0], value);
}

function isStatusKind(kind: unknown): kind is StatusKind {
    return typeof kind === 'string' && Object.hasOwn(DEFAULT_STATUS_COLOR, kind);
}
