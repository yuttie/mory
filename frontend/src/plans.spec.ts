import { describe, expect, it } from 'vitest';
import { readPlan, type MonthPlan } from '@/plans';
import fixtures from '../../fixtures/plans/cases.json';
import written from '../../fixtures/plans/written.json';
const A = '4955857d-3267-4b94-83f2-538a428970d7';
const C = '53b2a26e-a2c8-4e3c-a11b-a0d532237fe1';

describe('day plans', () => {
    for (const fixture of fixtures) {
        it(`shared validation: ${fixture.name}`, () => {
            if (fixture.valid) {
                expect(() => readPlan(fixture.yaml, '2026-10')).not.toThrow();
            }
            else {
                expect(() => readPlan(fixture.yaml, '2026-10')).toThrow();
            }
        });
    }
    for (const fixture of written) {
        it(`reads what moried writes: ${fixture.name}`, () => {
            // moried alone writes a month now; the web app must read what it writes.
            expect(readPlan(fixture.yaml, '2026-10')).toEqual(fixture.plan as MonthPlan);
        });
    }
    it('permits a UUID naming no task', () => {
        expect(readPlan(`2026-10-05:\n    - task: ${C}\n`, '2026-10')['2026-10-05'][0].task).toBe(C);
    });
    it('names the key an entry holds that a plan does not keep', () => {
        expect(() => readPlan(`2026-10-05:\n    - task: ${A}\n      origin: planned\n`, '2026-10')).toThrow('an entry holds a task UUID and an optional result, worked or missed, and no origin');
    });
    it('refuses malformed data before any rewrite can drop it', () => {
        for (const text of [
            '2026-02-30: []', '2026-11-01: []', '2026-10-05: nope', '- task: bad',
            `2026-10-05:\n    - task: ${A}\n      result: null`,
            `2026-10-05:\n    - task: ${A}\n      extra: data`,
            `2026-10-05:\n    - task: ${A}\n    - task: ${A}`,
        ]) {
            expect(() => readPlan(text, '2026-10'), text).toThrow();
        }
    });
});
