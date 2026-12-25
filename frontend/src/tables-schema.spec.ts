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

    it('says of a field what is wrong with it alone', () => {
        const said = (field: unknown) => metadataProblems({ table: { fields: { 'a/b': field } } });
        expect(said('relation')).toEqual([{ at: '/table/fields/a~1b', message: 'must have required property \'to\'' }]);
        expect(said({ type: 'number', units: 'kg' })).toEqual([{ at: '/table/fields/a~1b', key: 'units', message: 'must not have units' }]);
        expect(said('dates')[0].message).toMatch(/^must be one of text, integer/);
        expect(said({ type: 'choice', options: ['am'], default: 'pm' })).toEqual([{ at: '/table/fields/a~1b/default', message: 'is no value of its type: "pm"' }]);
    });
});
