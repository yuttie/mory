// The schema a note declares its table by is read by moried (`schema_of` in `backend/src/tables.rs`)
// and judged here as it is written: one file holds the two to each other.

import { describe, expect, it } from 'vitest';
import YAML from 'yaml';

import { MORIED_SCALARS } from '@/frontmatter';
import { metadataProblems } from '@/metadata-problems';

import fixture from '../../fixtures/tables/schemas.yaml?raw';

const cases = YAML.parse(fixture, MORIED_SCALARS) as { read: unknown[]; refused: unknown[] };

describe('the schema of a table', () => {
    it.each(cases.read.map((written) => [JSON.stringify(written), written]))('takes %s', (_name, written) => {
        expect(metadataProblems(written)).toEqual([]);
    });

    it.each(cases.refused.map((written) => [JSON.stringify(written), written]))('refuses %s', (_name, written) => {
        expect(metadataProblems(written)).not.toEqual([]);
    });

    it('says of a view and an action which column is not there', () => {
        const said = (rest: object) => metadataProblems({ table: { fields: { n: 'number', twice: '=n * 2' }, ...rest } });
        expect(said({ views: { a: { group: 'm' } } })).toEqual([{ at: '/table/views/a/group', message: 'names no field of the table: "m"' }]);
        expect(said({ actions: { a: { set: { n: 'one' } } } })).toEqual([{ at: '/table/actions/a/set/n', message: 'is no value of its column: "one"' }]);
        expect(said({ row_actions: { a: { edit: ['twice'] } } })[0].message).toMatch(/is worked out/);
        expect(said({ views: { a: { where: { n: [1, 'one'], twice: 'one' } } } })).toEqual([{ at: '/table/views/a/where/n', message: 'asks for what its column does not take: "one"' }]);
    });

    it('says of the search which column finds no row', () => {
        const said = (search: unknown) => metadataProblems({ table: { search, fields: { name: 'text', memo: 'note', twice: '=n * 2', n: 'number' } } });
        expect(said(['name', 'title'])).toEqual([{ at: '/table/search', message: 'names no field of the table: "title"' }]);
        expect(said('memo')).toEqual([{ at: '/table/search', message: 'names a column of notes, which are found by themselves: "memo"' }]);
        expect(said(['twice', 'n'])).toEqual([{ at: '/table/search', message: 'names a column that is worked out, where a row is found by what it records: "twice"' }]);
        expect(said([])).toEqual([{ at: '/table/search', message: 'must name a column, or be left out for rows no search is to find' }]);
    });

    it('says of a field what is wrong with it alone', () => {
        const said = (field: unknown) => metadataProblems({ table: { fields: { 'a/b': field } } });
        expect(said('relation')).toEqual([{ at: '/table/fields/a~1b', message: 'must have required property \'to\'' }]);
        expect(said({ type: 'number', units: 'kg' })).toEqual([{ at: '/table/fields/a~1b', key: 'units', message: 'must not have units' }]);
        expect(said('dates')[0].message).toMatch(/^must be one of text, integer/);
        expect(said({ type: 'choice', options: ['am'], default: 'pm' })).toEqual([{ at: '/table/fields/a~1b/default', message: 'is no value of its type: "pm"' }]);
    });
});
