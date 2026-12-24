// What the editor adds to CodeMirror's own reading of YAML, for a note's frontmatter and for a file
// that is YAML from its first line to its last, such as the settings under `.mory/`.

import { yamlLanguage } from '@codemirror/lang-yaml';
import { LanguageSupport, indentService } from '@codemirror/language';
import { type EditorState, type Extension, Prec, type Text } from '@codemirror/state';
import { keymap } from '@codemirror/view';

import { continueYamlList, yamlNodesAt } from '@/editor-yaml-list';

// CodeMirror reads a text in steps, at each edit and as far as it gets before it has to stop, and each
// step makes use of what the last one found. From some 3,000 characters of YAML on, @lezer/lr 1.4.8 with
// @lezer/common 1.5.0 makes more of that than it was, and has a key end where a later one does. So YAML
// is read from its start each time, up to a length a slow phone too reads within the 20 ms there are for
// it at a key press. A longer one is still read in steps.
const READ_WHOLE = 15_000;
const { parser } = yamlLanguage;
// Set in the language itself, since `yamlFrontmatter` takes the parser of a note's frontmatter from it.
Object.assign(yamlLanguage, {
    parser: parser.configure({
        wrap: (parse, input, fragments, ranges) => (
            fragments.length > 0 && ranges[ranges.length - 1].to - ranges[0].from <= READ_WHOLE
                ? parser.startParse(input, [], ranges)
                : parse
        ),
    }),
});

/// Goes on with a list at Enter, ahead of the bindings that would only start a line.
export const continuedLists: Extension = Prec.high(keymap.of([{ key: 'Enter', run: continueYamlList }]));

// What a line leaves to the lines below it: the value of a key, or what an item holds. Of a text of
// several lines the header stands on the line itself. A colon in a comment is no key's.
const MARKERS = String.raw`(?:- | )*`;
const KEY = String.raw`(?:"(?:\\.|[^"\\])*"|'(?:''|[^'])*'|(?!- )[^\s#"'](?:(?! #).)*)`;
const LEFT_OPEN = String.raw`(?: +[&!]\S*)*(?: +([|>]\S*))?(?: +#.*| *)$`;
const OPEN_KEY = new RegExp(`^(${MARKERS})${KEY}:${LEFT_OPEN}`);
const OPEN_ITEM = new RegExp(`^(${MARKERS})-${LEFT_OPEN}`);

/// Indents a line begun where `isYaml` says the text is YAML: one under a key that has no value yet,
/// as whatever goes there is, and one within a text of several lines, such as a prompt, as the line
/// above it. The language would put the first beside the key, and the second at the start of the text.
export function yamlIndentation(isYaml: (state: EditorState, pos: number) => boolean): Extension {
    return indentService.of(({ state, simulatedBreak, unit }, pos) => {
        // A line that is there already stays where it is: its indent says what it belongs to, and the
        // language would have each line of a text at the start of it.
        if (simulatedBreak === null) {
            return yamlLanguage.isActiveAt(state, pos, 1) ? null : undefined;
        }
        if (simulatedBreak !== pos || !isYaml(state, pos)) {
            return undefined;
        }
        const line = state.doc.lineAt(pos);
        const before = line.text.slice(0, pos - line.from);
        const nodes = yamlNodesAt(state, pos, -1);
        if (nodes.some(({ name }) => name === 'BlockLiteralContent')) {
            const indent = before.search(/[^ ]/);
            return indent === -1 ? undefined : indent;
        }
        if (isQuotedValue(state, nodes, pos)) {
            const start = state.doc.lineAt(nodes[0].from).text;
            return new RegExp(`^${MARKERS}`).exec(start)![0].length;
        }
        const key = OPEN_KEY.exec(before);
        const open = key ?? OPEN_ITEM.exec(before);
        if (open === null) {
            return undefined;
        }
        const column = open[1].length;
        const isText = open[2] !== undefined;
        return columnBelow(state.doc, line.number, column, isText) ?? (key !== null || isText ? column + unit : undefined);
    });
}

// Whether a place is right after the closing quote of a key's value. The language gives a line begun
// there no indent, so beside the marker of an item it would leave the item's keys.
function isQuotedValue({ doc }: EditorState, [quoted, pair, ...around]: ReturnType<typeof yamlNodesAt>, pos: number): boolean {
    return quoted.name === 'QuotedLiteral' && quoted.to === pos && pair.name === 'Pair'
        && pos - quoted.from > 1 && doc.sliceString(quoted.from, quoted.from + 1) === doc.sliceString(pos - 1, pos)
        && !around.some(({ name }) => /^Flow/.test(name));
}

// Where what a line leaves to those below it starts, for what is there already: a line further in or
// less far would part it. A list may stand at the column of its key itself.
function columnBelow(doc: Text, line: number, column: number, isText: boolean): number | null {
    for (let number = line + 1; number <= doc.lines; number++) {
        const { text } = doc.line(number);
        const indent = text.search(/[^ ]/);
        if (indent !== -1 && (isText || text[indent] !== '#')) {
            return indent > column || (!isText && indent === column && /^-(?: |$)/.test(text.slice(indent))) ? indent : null;
        }
    }
    return null;
}

/// The language of a file that is YAML throughout.
export function yamlFile(): LanguageSupport {
    return new LanguageSupport(yamlLanguage, [continuedLists, yamlIndentation(() => true)]);
}
