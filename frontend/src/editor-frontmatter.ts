// What the editor adds for a note's frontmatter, as extensions of CodeMirror.

import { linter, setDiagnosticsEffect } from '@codemirror/lint';
import { type Extension, RangeSetBuilder, StateEffect, StateField, type RangeSet, type Text } from '@codemirror/state';
import { EditorView, GutterMarker, gutterLineClass } from '@codemirror/view';

import { type FrontmatterNote, takesFrontmatter } from '@/frontmatter-note';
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
        EditorView.baseTheme({
            '.cm-lineNumbers .cm-line-with-error': { color: '#d32f2f', fontWeight: 'bold' },
            '.cm-lineNumbers .cm-line-with-warning': { color: '#b26a00', fontWeight: 'bold' },
        }),
    ];
}
