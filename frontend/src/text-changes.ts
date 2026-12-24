import { EditorSelection, type ChangeSet } from '@codemirror/state';

// What a text put in an editor from outside, as the answer of a save or a reload puts one, changes of
// the text there. An editor given these places alone leaves the rest where it was: its cursors, what
// is selected or folded, and the lines it shows. Given the whole text, it takes all of it for new.

interface Change { from: number, to: number, insert: string }

// Found by whole lines first, as notes are changed by lines and Git compares them, and only then within
// a line, so that a line put in above one that begins alike does not take a cursor there with it.
export function changesBetween(before: string, after: string): Change[] {
    const a = linesOf(before);
    const b = linesOf(after);
    const offsets = [0];
    for (const line of a) {
        offsets.push(offsets[offsets.length - 1] + line.length);
    }

    const changes: Change[] = [];
    const compare = (fromA: number, toA: number, fromB: number, toB: number) => {
        while (fromA < toA && fromB < toB && a[fromA] === b[fromB]) {
            fromA += 1;
            fromB += 1;
        }
        while (fromA < toA && fromB < toB && a[toA - 1] === b[toB - 1]) {
            toA -= 1;
            toB -= 1;
        }
        if (fromA === toA && fromB === toB) {
            return;
        }
        const linesA = a.slice(fromA, toA);
        const linesB = b.slice(fromB, toB);
        const kept = linesKept(linesA, linesB);
        if (kept.length === 0) {
            changes.push(changeWithin(offsets[fromA], linesA.join(''), linesB.join('')));
            return;
        }
        let [nextA, nextB] = [fromA, fromB];
        for (const { inA, inB } of kept) {
            compare(nextA, fromA + inA, nextB, fromB + inB);
            [nextA, nextB] = [fromA + inA + 1, fromB + inB + 1];
        }
        compare(nextA, toA, nextB, toB);
    };
    compare(0, a.length, 0, b.length);
    return changes;
}

// Where a selection of the text `before` is once `changes` are made of it. A cursor at the start of a
// line goes with that line where something is put in there, and any other stays before what is.
export function selectionAfter(selection: EditorSelection, changes: ChangeSet, before: string): EditorSelection {
    return EditorSelection.create(selection.ranges.map((range) => {
        const startsLine = range.from === 0 || before[range.from - 1] === '\n';
        return range.map(changes, startsLine ? 1 : -1);
    }), selection.mainIndex);
}

// Each with the break that ends it.
function linesOf(text: string): string[] {
    return text.match(/[^\n]*\n|[^\n]+$/g) ?? [];
}

interface KeptLine { inA: number, inB: number, before: KeptLine | undefined }

// The lines held once by each of two texts, as many of them as come in the same order in both: what is
// between two of these is compared by itself. Lines held more often, as blank ones are, say nothing of
// which became which.
function linesKept(a: string[], b: string[]): KeptLine[] {
    const [onceInA, onceInB] = [a, b].map((lines) => {
        const places = new Map<string, number | null>();
        lines.forEach((line, i) => places.set(line, places.has(line) ? null : i));
        return places;
    });
    // The longest run in order that ends lowest, for each length there is one of.
    const runs: KeptLine[] = [];
    a.forEach((line, inA) => {
        const inB = onceInB.get(line) ?? null;
        if (onceInA.get(line) !== inA || inB === null) {
            return;
        }
        let [low, high] = [0, runs.length];
        while (low < high) {
            const middle = (low + high) >> 1;
            if (runs[middle].inB < inB) {
                low = middle + 1;
            }
            else {
                high = middle;
            }
        }
        runs[low] = { inA, inB, before: runs[low - 1] };
    });
    const kept: KeptLine[] = [];
    for (let line = runs.at(-1); line !== undefined; line = line.before) {
        kept.push(line);
    }
    return kept.reverse();
}

// The change of one stretch of text into another, less what both begin and end with. A character of
// two code units is not cut in half.
function changeWithin(offset: number, before: string, after: string): Change {
    const shorter = Math.min(before.length, after.length);
    let start = 0;
    while (start < shorter && before[start] === after[start]) {
        start += 1;
    }
    if (start > 0 && /[\uD800-\uDBFF]/.test(before[start - 1])) {
        start -= 1;
    }
    let end = 0;
    while (end < shorter - start && before[before.length - 1 - end] === after[after.length - 1 - end]) {
        end += 1;
    }
    if (end > 0 && /[\uDC00-\uDFFF]/.test(before[before.length - end])) {
        end -= 1;
    }
    return { from: offset + start, to: offset + before.length - end, insert: after.slice(start, after.length - end) };
}
