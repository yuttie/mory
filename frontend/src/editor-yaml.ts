// What the editor adds to CodeMirror's own reading of YAML, for a note's frontmatter and for a file
// that is YAML from its first line to its last, such as the settings under `.mory/`.

import { yamlLanguage } from '@codemirror/lang-yaml';
import { LanguageSupport, indentService } from '@codemirror/language';
import { type EditorState, type Extension, Prec, type Text } from '@codemirror/state';
import { keymap } from '@codemirror/view';

import { continueYamlList, yamlNodesAt } from '@/editor-yaml-list';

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
        if (simulatedBreak !== pos || !isYaml(state, pos)) {
            return undefined;
        }
        const line = state.doc.lineAt(pos);
        const before = line.text.slice(0, pos - line.from);
        if (yamlNodesAt(state, pos, -1).some(({ name }) => name === 'BlockLiteralContent')) {
            const indent = before.search(/[^ ]/);
            return indent === -1 ? undefined : indent;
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
