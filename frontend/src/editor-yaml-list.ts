// Enter in a list of YAML, which CodeMirror goes on with in Markdown alone.

import { yamlLanguage } from '@codemirror/lang-yaml';
import { ensureSyntaxTree, syntaxTree } from '@codemirror/language';
import type { EditorState, StateCommand, Text } from '@codemirror/state';

// An item's marker, with the markers of the lists it is in where they are on its line.
const MARKER = /^((?:- | )*)-(?: +|$)/;

/// Starts the next item of a list, or ends the list from an item with nothing in it yet.
export const continueYamlList: StateCommand = ({ state, dispatch }) => {
    const { doc, selection } = state;
    const { empty, head } = selection.main;
    if (state.readOnly || !empty || selection.ranges.length > 1 || !yamlLanguage.isActiveAt(state, head)) {
        return false;
    }
    const line = doc.lineAt(head);
    const marker = MARKER.exec(line.text);
    if (marker === null || head < line.from + marker[0].length) {
        return false;
    }
    const column = marker[1].length;
    const start = line.from + marker[0].length;
    const within = yamlNodesAt(state, start, 1);

    // What an item holds may start on a line below, and would be left to another item or to none.
    const written = line.text.slice(marker[0].length);
    if (/^(?:[&!]\S*)? *(?:#.*)?$/.test(written) && isFurtherIn(doc, line.number, column)) {
        return false;
    }

    if (written === '') {
        // Of a text in lines, only its own list ends.
        const next = within.some(({ name }) => name === 'BlockLiteralContent') ? column : keyColumn(doc, line.number, column);
        dispatch(state.update({
            changes: { from: line.from, to: line.to, insert: ' '.repeat(next) },
            selection: { anchor: line.from + next },
            scrollIntoView: true,
            userEvent: 'input',
        }));
        return true;
    }

    // An item of keys goes on with its next key, and one that begins a text in lines with the text,
    // which a new line is indented for.
    if (within.some(({ name, from }) => /^Block(?:Mapping|Literal)$/.test(name) && from > line.from + column)) {
        return false;
    }
    // Part of what is in quotes or brackets is no item.
    if (yamlNodesAt(state, head, -1).some(({ name, from, to }) => /^(?:QuotedLiteral|FlowSequence|FlowMapping)$/.test(name) && from < head && head < to)) {
        return false;
    }
    const before = written.slice(0, head - start);
    const after = written.slice(head - start);
    const insert = `${state.lineBreak}${' '.repeat(column)}${marker[0].slice(column)}`;
    const from = start + before.trimEnd().length;
    dispatch(state.update({
        changes: { from, to: head + after.length - after.trimStart().length, insert },
        selection: { anchor: from + insert.length },
        scrollIntoView: true,
        userEvent: 'input',
    }));
    return true;
};

/// The nodes around a place, the innermost first; `side` says which of two that meet there.
export function yamlNodesAt(state: EditorState, offset: number, side: -1 | 1): { name: string; from: number; to: number }[] {
    const nodes = [];
    const tree = ensureSyntaxTree(state, state.doc.lineAt(offset).to) ?? syntaxTree(state);
    for (let node: ReturnType<typeof tree.resolveInner> | null = tree.resolveInner(offset, side); node !== null; node = node.parent) {
        nodes.push({ name: node.name, from: node.from, to: node.to });
    }
    return nodes;
}

// Whether the next line after an item's with anything on it is a part of the item.
function isFurtherIn(doc: Text, itemLine: number, column: number): boolean {
    for (let number = itemLine + 1; number <= doc.lines; number++) {
        const { text } = doc.line(number);
        const indent = text.search(/[^ ]/);
        if (indent !== -1 && text[indent] !== '#') {
            return indent > column;
        }
    }
    return false;
}

// The column of the key a list is under, for the next key beside it. The list may stand at that
// column itself.
function keyColumn(doc: Text, itemLine: number, column: number): number {
    for (let number = itemLine - 1; number > 0; number--) {
        const { text } = doc.line(number);
        const indent = text.search(/[^ ]/);
        if (indent !== -1 && text[indent] !== '#' && (indent < column || (indent === column && text[indent] !== '-'))) {
            return /^(?:- | )*/.exec(text)![0].length;
        }
    }
    return 0;
}
