import YAML from 'yaml';
import { describe, expect, it } from 'vitest';

import {
    hasKey,
    indentBlock,
    quoteIndentedText,
    sameValue,
    stringifyQuotingIndented,
    stringifyWithFlowAlarms,
} from '@/frontmatter';

describe('hasKey', () => {
    it('matches a mapping entry by its key', () => {
        const map = YAML.parseDocument('task: 1\n"status": 2\n').contents;
        if (!YAML.isMap(map)) {
            throw new Error('Not a mapping.');
        }
        expect(map.items.map((pair) => [hasKey(pair, 'task'), hasKey(pair, 'status')])).toEqual([[true, false], [false, true]]);
    });
});

describe('indentBlock', () => {
    it('indents each line but leaves blank ones blank, without the final line break', () => {
        expect(indentBlock('a:\n\n  b\n', 4, '\r\n')).toBe('    a:\r\n\r\n      b');
    });
});

describe('sameValue', () => {
    it('compares values, not the order of their keys', () => {
        expect(sameValue({ b: [1, 2], a: { c: 'x' } }, { a: { c: 'x' }, b: [1, 2] })).toBe(true);
        expect(sameValue({ b: [2, 1] }, { b: [1, 2] })).toBe(false);
        expect(sameValue({ a: 1 }, { a: 1, b: undefined })).toBe(false);
    });
});

describe('stringifyWithFlowAlarms', () => {
    it('writes a list under alarms on the line that names it, and nothing else that way', () => {
        expect(stringifyWithFlowAlarms({
            tags: ['a', 'b'],
            task: { alarms: { due_by: ['09:00'], deadline: [] }, scheduled_dates: ['2026-09-28'] },
            alarms: { timed: ['-10m', '0m'] },
            categories: { meeting: { alarms: ['-1h'] } },
        }, { indent: 4 })).toBe(`tags:
    - a
    - b
task:
    alarms:
        due_by: [09:00]
        deadline: []
    scheduled_dates:
        - 2026-09-28
alarms:
    timed: [-10m, 0m]
categories:
    meeting:
        alarms: [-1h]
`);
    });

    // Written as a block, each of these would read back with four more spaces on every line.
    it('reads back text whose first line starts with a space as it was', () => {
        const value = {
            list: [{ text: '  indented\nthen not' }],
            map: { text: '\n  after a blank line\n' },
            text: ' one space\n',
            long: `  ${'word '.repeat(30)}\nand more`,
        };
        expect(YAML.parse(stringifyWithFlowAlarms(value, { indent: 4 }))).toEqual(value);
    });

    it('still writes other text over several lines as a block', () => {
        expect(stringifyWithFlowAlarms({ text: 'one\n  two\n' }, { indent: 4 }))
            .toBe('text: |\n    one\n      two\n');
    });
});

describe('quoteIndentedText', () => {
    it('reads back text whose first line starts with a space, written at any indent', () => {
        const value = { map: { text: '  indented\nthen not' }, list: ['  indented\nthen not'] };
        for (const indent of [2, 4, 8]) {
            expect(YAML.parse(stringifyQuotingIndented(value, { indent }))).toEqual(value);
        }
    });

    // As the task editor writes a note back: a block the author wrote, in a key nothing here knows.
    it('quotes such text in a document read from a note', () => {
        const document = YAML.parseDocument('custom: |4-\n      indented\n    then not\nother: |\n    one\n');
        quoteIndentedText(document);
        expect(document.toString({ indent: 4 })).toBe('custom: "  indented\\nthen not"\nother: |\n    one\n');
    });
});
