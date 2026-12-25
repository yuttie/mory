import { describe, expect, it } from 'vitest';

import { type ColumnType, type TableColumn, datetimeText, faultOf, isTableNote, newTableNote, placesOf, widthsOf } from '@/tables';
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
    const [narrow, wide] = widthsOf({ columns: [column('a', 'text'), column('b', 'text')], rows: [['x', 'あ'.repeat(100)]] });
    expect(narrow).toBe(64);
    expect(wide).toBe(320);
});

it('begins a table with a note that reads as one', () => {
    const metadata = metadataOf(newTableNote('Loads'));
    expect(isTableNote({ path: 'a.md', metadata })).toBe(true);
    expect(metadataProblems(metadata)).toEqual([]);
});
