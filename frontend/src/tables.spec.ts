import { describe, expect, it } from 'vitest';

import {
    type ColumnType, type Table, type TableAnswer, type TableArrangement, type TableColumn,
    assembled, begunBy, begunFrom, datetimeText, declaringNoteOf, faultOf, groupsOf, isTableNote, matching, nameInAddress, needsWrittenRow, newTableNote, numberText, placeOf, placeSought, placesOf, shownText,
    sumsOf, tagsHeld, widthsOf,
} from '@/tables';

import fileCases from '../../fixtures/tables/files.json';
import viewCases from '../../fixtures/tables/views.json';
import { metadataProblems } from '@/metadata-problems';
import { metadataOf } from '@/frontmatter-help';

function column(name: string, type: ColumnType, more: Partial<TableColumn> = {}): TableColumn {
    return { name, type, required: false, declared: true, ...more };
}

const table = {
    columns: [column('day', 'date'), column('item', 'text'), column('price', 'number')],
    rows: [
        ['2026-12-20', 'Pen', '120'],
        ['2026-12-21', 'paper', '9.5'],
        ['2026-12-20', '', ''],
        ['2026-12-22', 'Pen case', '60'],
    ],
};

describe('the files of a table', () => {
    const entries = new Map<string, { path: string; metadata: unknown }>();
    for (const path of fileCases.declaring) {
        entries.set(path, { path, metadata: { table: { fields: { file: 'text' } } } });
    }
    for (const path of fileCases.plain) {
        entries.set(path, { path, metadata: null });
    }

    it.each(Object.entries(fileCases.files))('%s holds rows of %s, as moried reads it', (path, note) => {
        expect(declaringNoteOf(path, (one) => entries.get(one))?.path ?? null).toBe(note);
    });

    it('are not taken from a note that does not read, which may declare a table', () => {
        const unread = new Map([...entries, ['item.2.md', { path: 'item.2.md', metadata: { error: 'did not find expected key' } }]]);
        expect(declaringNoteOf('item.2.csv', (one) => unread.get(one))).toBeUndefined();
        expect(declaringNoteOf('item.3.csv', (one) => unread.get(one))?.path).toBe('item.md');
    });

    it('are a note no more than its table is', () => {
        expect(declaringNoteOf('item.md', (one) => entries.get(one))).toBeUndefined();
    });
});

describe('a table given in part', () => {
    const { rows: _rows, ...head }: Table = {
        note: 'a.md', csv: 'a.csv', title: null, version: 'v2', key: null, columns: [column('x', 'text')], rows: [],
        views: [], actions: [], row_actions: [], problems: [], problem_count: 0,
    };
    const held: Table = {
        ...head,
        version: 'v1',
        rows: [['1'], ['2'], ['3']],
        derived: [['1a', '2a', '3a'], ['1b', '2b', '3b']],
        files: [{ csv: 'a.csv', tag: 'one', count: 2 }, { csv: 'a.2.csv', tag: 'none', count: 0 }, { csv: 'a.3.csv', tag: 'three', count: 1 }],
    };

    it('takes the rows left out from the one held, wherever they are now', () => {
        const answer: TableAnswer = {
            ...head,
            files: [
                { csv: 'a.2.csv', tag: 'new', count: 2, rows: [['8'], ['9']], derived: [['8a', '9a'], ['8b', '9b']] },
                { csv: 'a.3.csv', tag: 'three', count: 1 },
                { csv: 'a.4.csv', tag: 'none', count: 0 },
                { csv: 'a.5.csv', tag: 'one', count: 2 },
            ],
        };
        const table = assembled(answer, held);
        expect(table).toEqual({
            ...head,
            rows: [['8'], ['9'], ['3'], ['1'], ['2']],
            derived: [['8a', '9a', '3a', '1a', '2a'], ['8b', '9b', '3b', '1b', '2b']],
            files: [{ csv: 'a.2.csv', tag: 'new', count: 2 }, { csv: 'a.3.csv', tag: 'three', count: 1 }, { csv: 'a.4.csv', tag: 'none', count: 0 }, { csv: 'a.5.csv', tag: 'one', count: 2 }],
        });
        expect(tagsHeld(table)).toEqual(['new', 'three', 'none', 'one']);
    });

    it('is taken as it is from a moried that gives every row', () => {
        const whole: Table = { ...head, rows: [['4']] };
        expect(assembled(whole, held)).toEqual(whole);
        // Nothing of it is known by a tag.
        expect(tagsHeld(whole)).toEqual([]);
        expect(tagsHeld(null)).toEqual([]);
    });

    it('is no table where rows are left out that are not held', () => {
        expect(() => assembled({ ...head, files: [{ csv: 'a.csv', tag: 'other', count: 1 }] }, held)).toThrow('a.csv');
        expect(() => assembled({ ...head, files: [{ csv: 'a.csv', tag: 'one', count: 1 }] }, null)).toThrow('a.csv');
    });

    it('is asked for by no more tags than an address holds, the last ones', () => {
        const many = { ...held, files: Array.from({ length: 1000 }, (_, at) => ({ csv: `a.${at}.csv`, tag: String(at).padStart(16, '0'), count: 0 })) };
        expect(tagsHeld(many).at(-1)).toBe('0000000000000999');
        expect(tagsHeld(many).join(',').length).toBeLessThan(6000);
    });
});

describe('placesOf', () => {
    it('gives the last recorded first', () => {
        expect(placesOf(table, '', null)).toEqual([3, 2, 1, 0]);
    });

    it('orders by a column as its type compares, with what is empty last either way', () => {
        expect(placesOf(table, '', { column: 2, descending: false })).toEqual([1, 3, 0, 2]);
        expect(placesOf(table, '', { column: 2, descending: true })).toEqual([0, 3, 1, 2]);
        expect(placesOf(table, '', { column: 0, descending: false })).toEqual([0, 2, 1, 3]);
    });

    it('keeps the rows holding every word, in any cell and either case', () => {
        expect(placesOf(table, 'pen', null)).toEqual([3, 0]);
        expect(placesOf(table, 'PEN 12-22', null)).toEqual([3]);
        expect(placesOf(table, 'tape', null)).toEqual([]);
    });

    it('looks for no word in the path of an image, which is not shown', () => {
        const columns = [column('name', 'text'), column('photo', 'image')];
        const rows = [['pen', 'photos/paper.png'], ['paper', 'photos/pen.png']];
        expect(placesOf({ columns, rows }, 'pen', null)).toEqual([0]);
        expect(placesOf({ columns, rows }, 'png', null)).toEqual([]);
    });

    it('takes a column gone since for none', () => {
        expect(placesOf(table, '', { column: 9, descending: false })).toEqual([3, 2, 1, 0]);
    });
});

describe('faultOf', () => {
    it('finds what moried would refuse for its form', () => {
        expect(faultOf(column('a', 'integer'), '1.5', false)).not.toBeNull();
        expect(faultOf(column('a', 'number'), '1e3', false)).not.toBeNull();
        expect(faultOf(column('a', 'number'), '-1.5', false)).toBeNull();
        expect(faultOf(column('a', 'url'), 'javascript:alert(1)', false)).not.toBeNull();
        expect(faultOf(column('a', 'url'), 'https://example.com/', false)).toBeNull();
        expect(faultOf(column('a', 'image'), 'note.md', false)).not.toBeNull();
        expect(faultOf(column('a', 'image'), '/photos/pen.JPG', false)).toBeNull();
    });

    it('needs a value where one is required, and for the key', () => {
        expect(faultOf(column('a', 'text'), '', false)).toBeNull();
        expect(faultOf(column('a', 'text', { required: true }), '', false)).toBe('Required');
        expect(faultOf(column('a', 'text'), '', true)).toBe('Required');
    });
});

describe('datetimeText', () => {
    it.each([
        ['2026-12-20 09:00:00+09:00', '2026-12-20 09:00'],
        ['2026-12-20 09:00:30+09:00', '2026-12-20 09:00:30'],
        // moried takes one without its seconds as well.
        ['2026-12-20 09:00+09:00', '2026-12-20 09:00'],
        ['2026-12-20 09:00:00+02:00', '2026-12-20 09:00:00+02:00'],
        ['2026-12-20 09:00:00Z', '2026-12-20 09:00:00Z'],
        ['2026-12-20T09:00:00+09:00', '2026-12-20T09:00:00+09:00'],
        ['2026-02-30 09:00:00+09:00', '2026-02-30 09:00:00+09:00'],
        ['2026-12-20 29:00:00+09:00', '2026-12-20 29:00:00+09:00'],
        ['yesterday, or the day before that', 'yesterday, or the day before that'],
        ['', ''],
    ])('lists %j as %j', (value, text) => {
        expect(datetimeText(value, 'Asia/Tokyo')).toBe(text);
    });
});

it('gives a column the width of its longest text, within bounds', () => {
    const [narrow, wide, pictured] = widthsOf({
        columns: [column('a', 'text'), column('b', 'text'), column('c', 'image')],
        rows: [['x', 'あ'.repeat(100), 'photos/fern-in-the-shade.png']],
    });
    expect(pictured).toBe(narrow);
    expect(narrow).toBe(64);
    expect(wide).toBe(320);
});

it('begins a table with a note that reads as one', () => {
    const metadata = metadataOf(newTableNote('Loads'));
    expect(isTableNote({ path: 'a.md', metadata })).toBe(true);
    expect(metadataProblems(metadata)).toEqual([]);
});

// `backend/src/tables/tests.rs` holds moried to the same views.
describe('a view', () => {
    const { columns, rows, today, views } = viewCases as unknown as {
        today: string;
        columns: TableColumn[];
        rows: string[][];
        views: { given: TableArrangement; rows: number[]; sums: Record<string, string>; groups: { value: string; count: number; sums?: Record<string, string> }[] }[];
    };

    it.each(views.map((view) => [view.given.name, view] as const))('shows, as "%s", what the fixture says', (_name, { given, ...expected }) => {
        const table = { columns, rows };
        const shown = matching(table, given.where, today);
        expect(shown).toEqual(expected.rows);
        expect(sumsOf(table, shown, given.sum)).toEqual(expected.sums);
        const groups = given.group === undefined ? [] : groupsOf(table, shown, given.group);
        expect(groups.map(({ value, places }) => ({ value, count: places.length, sums: sumsOf(table, places, given.sum) })))
            .toEqual(expected.groups.map((group) => ({ sums: {}, ...group })));
    });

    it('is narrowed and put in order further', () => {
        expect(placesOf({ columns, rows }, 'am', { column: 4, descending: false }, [0, 1, 5])).toEqual([5, 0]);
    });
});

describe('numberText', () => {
    it.each([
        [0.1 + 0.2, '0.3'], [-0, '0'], [1 / 3, '0.3333333333'], [1e-7, '0.0000001'], [1.5e21, '1500000000000000000000'],
        [-1234.5, '-1234.5'], [100, '100'], [123456789012, '123456789012'], [-1234567890.5, '-1234567891'], [4901234567894.25, '4901234567894'],
        [916627456.25, '916627456.2'], [916627456.75, '916627456.8'],
    ])('writes %d as moried does', (number, text) => {
        expect(numberText(number)).toBe(text);
    });
});

describe('shownText', () => {
    const column = (rest: Partial<TableColumn>): TableColumn => ({ name: 'n', type: 'number', required: false, declared: true, ...rest });

    it('rounds only what is worked out', () => {
        expect(shownText(column({ unit: 'kg' }), '1.2345')).toBe('1.2345 kg');
        expect(shownText(column({ formula: '=a' }), '1.2345')).toBe('1.23');
        expect(shownText(column({ formula: '=a' }), '0.012345')).toBe('0.0123');
        expect(shownText(column({ formula: '=a', decimals: 1, unit: 'g' }), '20')).toBe('20.0 g');
        expect(shownText(column({ formula: '=a', unit: 'g' }), '')).toBe('');
        expect(shownText(column({ formula: '=a', type: 'date' }), '2026-12-26')).toBe('2026-12-26');
    });
});

describe('begunBy', () => {
    const table = {
        columns: ['day', 'trip', 'weight', 'memo'].map((name) => ({ name, type: 'text', required: false, declared: true })),
        rows: [['2026-12-20', '1', '45', '/a.md']],
        derived: [['2']],
    } as unknown as Table;

    it('takes what the action sets of the row, and nothing else', () => {
        const action = { name: 'Next', set: [{ column: 'trip', derived: 0 }, { column: 'day', text: '=today' }, { column: 'weight', from: 'weight' }, { column: 'memo', from: 'day' }], edit: ['weight'] };
        expect(begunBy(table, action, 0)).toEqual({ title: 'Next', values: { trip: '2', weight: '45', memo: '2026-12-20' }, clock: { day: '=today' }, edit: ['weight'] });
    });

    it('takes an action of what is typed, or of no row', () => {
        const action = { name: 'Another', set: [{ column: 'day', from: 'day' }, { column: 'memo', from: 'memo' }, { column: 'trip', text: '1' }, { column: 'at', text: '=now' }], edit: [] };
        expect(begunFrom(action, { day: '2026-12-26', trip: '4', weight: '45' })).toEqual({ title: 'Another', values: { day: '2026-12-26', memo: '', trip: '1' }, clock: { at: '=now' }, edit: [] });
        expect(begunBy(table, { ...action, set: action.set.slice(2) }, null).values).toEqual({ trip: '1' });
    });
});

describe('needsWrittenRow', () => {
    it('is so of what moried works out, and of what another table may name the row by', () => {
        const action = { name: 'Next', set: [{ column: 'a', from: 'b' }, { column: 'c', text: '1' }], edit: [] };
        expect(needsWrittenRow(action)).toBe(false);
        expect(needsWrittenRow({ ...action, into: 'other.csv' })).toBe(true);
        expect(needsWrittenRow({ ...action, into: 'other.csv', set: action.set.slice(1) })).toBe(false);
        expect(needsWrittenRow({ ...action, set: [{ column: 'a', derived: 0 }] })).toBe(true);
    });
});

describe('placeSought', () => {
    const columns = [column('id', 'text'), column('title', 'text'), column('tags', 'choices')];
    const rows = [['a', 'Heron', 'birds'], ['b', '', 'birds;water'], ['c', 'Stork', ''], ['d', 'Heron', 'water']];

    it('is where the row of the key is', () => {
        expect(placeSought({ columns, rows, key: 'id', search: ['title'] }, { key: 'd' })).toBe(3);
        expect(placeSought({ columns, rows, key: 'id', search: ['title'] }, { key: 'x' })).toBeNull();
        // The table has none now.
        expect(placeSought({ columns, rows, key: null, search: ['title'] }, { key: 'd' })).toBeNull();
    });

    it('is where a row of the name is, the nearest to where it was', () => {
        const table = { columns, rows, key: null, search: ['title', 'tags'] };
        expect(placeSought(table, { row: 0, name: 'Heron' })).toBe(0);
        expect(placeSought(table, { row: 4, name: 'Heron' })).toBe(3);
        expect(placeSought(table, { row: 0, name: 'Stork' })).toBe(2);
        // By the next column, where the first is empty, as the search names it.
        expect(placeSought(table, { row: 1, name: 'birds, water' })).toBe(1);
        expect(placeSought(table, { row: 1, name: 'birds' })).toBeNull();
        expect(placeSought({ columns, rows, key: null }, { row: 0, name: 'Heron' })).toBeNull();
    });

    it('is where the row of a name too long for an address is', () => {
        const name = '🐦鷺'.repeat(500);
        const table = { columns, rows: [['a', 'Heron', ''], ['b', name, '']], key: null, search: ['title'] };
        expect(nameInAddress(name)).toBe('🐦鷺'.repeat(50));
        expect(placeSought(table, { row: 1, name: nameInAddress(name) })).toBe(1);
    });
});

describe('placeOf', () => {
    const table = {
        version: 'v2',
        columns: ['day', 'trip'].map((name) => ({ name, type: 'text' as const, required: false, declared: true })),
        rows: [['1', 'a'], ['2', 'b'], ['1', 'a'], ['3', 'c']],
    };

    it('is last for a row added, while nothing else changed', () => {
        expect(placeOf(table, { day: 'x', trip: 'x' }, null, 'v2')).toBe(3);
    });

    it('is where a row changed reads so, though one above it was deleted since it was read', () => {
        expect(placeOf(table, { day: '2', trip: 'b' }, 2, 'v2')).toBe(1);
    });

    it('is the last that reads so once something did', () => {
        expect(placeOf(table, { day: '1', trip: 'a' }, null, 'v1')).toBe(2);
        expect(placeOf(table, { day: '9', trip: 'a' }, 0, 'v1')).toBeNull();
    });
});
