// What the editor adds for a note's frontmatter, as extensions of CodeMirror.

import { type Completion, type CompletionContext, type CompletionResult, autocompletion, snippet, startCompletion } from '@codemirror/autocomplete';
import { yamlFrontmatter } from '@codemirror/lang-yaml';
import { type LRLanguage, type LanguageSupport, indentNodeProp } from '@codemirror/language';
import { linter, setDiagnosticsEffect } from '@codemirror/lint';
import { EditorState, type Extension, RangeSetBuilder, StateEffect, StateField, type RangeSet, type Text } from '@codemirror/state';
import { EditorView, GutterMarker, gutterLineClass, tooltips } from '@codemirror/view';

import { continuedLists, yamlIndentation } from '@/editor-yaml';
import { type FrontmatterOption, completionsAt } from '@/frontmatter-completion';
import { type FrontmatterNote, takesFrontmatter } from '@/frontmatter-note';
import { frontmatterSpan, isInFrontmatter } from '@/frontmatter-place';
import { frontmatterProblems } from '@/frontmatter-problems';
import { presentIn } from '@/present';

/// Says that what is known of the note changed, as when the categories arrive, so that it is
/// checked again without an edit.
export const frontmatterNoteChanged = StateEffect.define<null>();

// Long enough for a word to be finished before it is called a mistake.
const CHECK_DELAY_MS = 500;

class LineMark extends GutterMarker {
    constructor(readonly elementClass: string) {
        super();
    }

    eq(other: LineMark): boolean {
        return this.elementClass === other.elementClass;
    }
}

const ERROR_LINE = new LineMark('cm-line-with-error');
const WARNING_LINE = new LineMark('cm-line-with-warning');

// Marks the number of each line with a mistake, which is seen where the mistake itself is scrolled
// aside or a letter wide. A gutter of its own would take its width from every note without one.
const markedLines = StateField.define<RangeSet<GutterMarker>>({
    create: () => new RangeSetBuilder<GutterMarker>().finish(),
    update(marked, transaction) {
        for (const effect of transaction.effects) {
            if (effect.is(setDiagnosticsEffect)) {
                return linesOf(transaction.state.doc, effect.value);
            }
        }
        return marked.map(transaction.changes);
    },
    provide: (field) => gutterLineClass.from(field),
});

function linesOf(doc: Text, diagnostics: readonly { from: number; severity: string }[]): RangeSet<GutterMarker> {
    const marks = new Map<number, LineMark>();
    for (const { from, severity } of diagnostics) {
        const line = doc.lineAt(Math.min(from, doc.length)).from;
        if (severity === 'error' || !marks.has(line)) {
            marks.set(line, severity === 'error' ? ERROR_LINE : WARNING_LINE);
        }
    }
    const builder = new RangeSetBuilder<GutterMarker>();
    for (const [line, mark] of [...marks].sort(([a], [b]) => a - b)) {
        builder.add(line, line, mark);
    }
    return builder.finish();
}

// Lists and messages are kept to the panes of the note, which cut off what reaches out of them, and
// not to the window: it is wider by the sidebar, where how to write the frontmatter is shown.
const withinPanes: Extension = [
    tooltips({
        tooltipSpace: ({ dom }) => (dom.closest('.editable-viewer') ?? dom).getBoundingClientRect(),
    }),
    EditorView.baseTheme({
        '.cm-tooltip': { maxWidth: '100cqw' },
    }),
];

// Where a note's frontmatter is not closed, the language reads all of the note as YAML.
const isFrontmatter = (state: EditorState, pos: number) => isInFrontmatter(frontmatterSpan(state.doc.toString()), pos);

/// Reads the frontmatter as YAML and the text after it as `text`, which is what colours, folds,
/// indents and comments each. To Markdown the keys are a paragraph that the closing fence makes a
/// heading of.
export function withFrontmatter(text: LanguageSupport): Extension {
    const { language, support } = yamlFrontmatter({ content: text });
    return [
        // At the first line of the text and the end of the last it is the whole that is asked, not the
        // text. A line begun there would start at the margin, where Markdown keeps to the line above.
        (language as LRLanguage).configure({ props: [indentNodeProp.add({ Document: () => null })] }),
        support,
        EditorState.languageData.of((state, pos, side) => (
            side > 0 && pos === state.doc.length && !isFrontmatter(state, pos) ? state.facet(text.language.data) : []
        )),
        continuedLists,
    ];
}

/// Marks each mistake in the frontmatter where it is, and says what it is when pointed at.
export function frontmatterMarks(noteOf: () => FrontmatterNote | undefined): Extension {
    return [
        linter(({ state }) => {
            const note = noteOf();
            return note === undefined || !takesFrontmatter(note.path)
                ? []
                : frontmatterProblems(state.doc.toString(), note, presentIn(note.zone));
        }, {
            delay: CHECK_DELAY_MS,
            needsRefresh: ({ transactions }) => transactions.some(({ effects }) => effects.some((effect) => effect.is(frontmatterNoteChanged))),
        }),
        markedLines,
        withinPanes,
        EditorView.baseTheme({
            '.cm-lineNumbers .cm-line-with-error': { color: '#c62828', fontWeight: 'bold' },
            '.cm-lineNumbers .cm-line-with-warning': { color: '#9a5b00', fontWeight: 'bold' },
            '&dark .cm-lineNumbers .cm-line-with-error': { color: '#ff8a80' },
            '&dark .cm-lineNumbers .cm-line-with-warning': { color: '#ffb74d' },
        }),
    ];
}

/// Offers what may be written at the cursor, in the frontmatter alone: this takes the place of what
/// the language itself would offer, which for Markdown is every HTML tag at each `<`.
export function frontmatterCompletion(noteOf: () => FrontmatterNote | undefined): Extension {
    const offered = ({ state, pos, explicit }: CompletionContext): CompletionResult | null => {
        const note = noteOf();
        if (note === undefined || !takesFrontmatter(note.path)) {
            return null;
        }
        const found = completionsAt(state.doc.toString(), pos, explicit, note, presentIn(note.zone));
        return found === null
            ? null
            : { from: found.from, to: found.to, options: found.options.map(completionOf), filter: found.narrows };
    };
    return [autocompletion({ override: [offered] }), yamlIndentation(isFrontmatter), withinPanes];
}

const COMPLETION_TYPES = { key: 'property', value: 'constant', example: 'text' } as const;

function completionOf({ label, detail, info, kind, insert, goesOn }: FrontmatterOption, index: number): Completion {
    // Without a field a snippet leaves the cursor in front of what it inserts.
    const apply = snippet(insert.includes('${') ? insert : `${insert}\${}`);
    return {
        label,
        detail,
        info,
        type: COMPLETION_TYPES[kind],
        // In the order they are listed, which is the schema's, where what is typed prefers none.
        sortText: String(index).padStart(4, '0'),
        apply: (view, completion, from, to) => {
            apply(view, completion, from, to);
            if (goesOn) {
                startCompletion(view);
            }
        },
    };
}
