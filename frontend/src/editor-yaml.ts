// What the editor adds to CodeMirror's own reading of YAML, for a note's frontmatter and for a file
// that is YAML from its first line to its last, such as the settings under `.mory/`.

import { yamlLanguage } from '@codemirror/lang-yaml';
import { LanguageSupport, indentService } from '@codemirror/language';
import { type EditorState, type Extension, Prec } from '@codemirror/state';
import { keymap } from '@codemirror/view';

import { continueYamlList, yamlNodesAt } from '@/editor-yaml-list';

/// Goes on with a list at Enter, ahead of the bindings that would only start a line.
export const continuedLists: Extension = Prec.high(keymap.of([{ key: 'Enter', run: continueYamlList }]));

// A line that leaves to those below it the value of a key, or a text of several lines, whose header
// stands beside the key or an item's marker. A colon in a comment is no key's.
const MARKERS = String.raw`(?:- | )*`;
const KEY = String.raw`(?:"(?:\\.|[^"\\])*"|'(?:''|[^'])*'|(?!- )[^\s#"'](?:(?! #).)*)`;
const PROPERTIES = String.raw`(?: +[&!]\S*)*`;
const TEXT_HEADER = String.raw` +[|>]\S*`;
const REST = String.raw`(?: +#.*| *)$`;
const OPEN_KEY = new RegExp(`^(${MARKERS})${KEY}:${PROPERTIES}(?:${TEXT_HEADER})?${REST}`);
const TEXT_ITEM = new RegExp(`^(${MARKERS})-${PROPERTIES}${TEXT_HEADER}${REST}`);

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
        const open = OPEN_KEY.exec(before) ?? TEXT_ITEM.exec(before);
        return open === null ? undefined : open[1].length + unit;
    });
}

/// The language of a file that is YAML throughout.
export function yamlFile(): LanguageSupport {
    return new LanguageSupport(yamlLanguage, [continuedLists, yamlIndentation(() => true)]);
}
