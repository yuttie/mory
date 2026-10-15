import { describe, expect, it } from 'vitest';
import { collectUndone, putPlanEntry, readPlan, writePlan, type MonthPlan } from '@/plans';
import fixtures from '../../fixtures/plans/cases.json';
import written from '../../fixtures/plans/written.json';
const A = '3f6a9c20-5d17-4e88-a2b4-70c91e5d8f13';
const B = '8c1d52e4-6b0f-4a37-9d28-1e5f7a90c3b6';
const C = 'b7e04d95-1c3a-4f62-8e17-d92a6c0b5f48';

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
        it(`shared writing: ${fixture.name}`, () => {
            const plan = fixture.plan as MonthPlan;
            expect(writePlan(plan)).toBe(fixture.yaml);
            expect(readPlan(fixture.yaml, '2026-10')).toEqual(plan);
        });
    }
    it('keeps order, deduplicates daily tasks, records interruptions and permits unknown UUIDs', () => {
        const plan: MonthPlan = {};
        putPlanEntry(plan, '2026-10-05', A, 'planned');
        putPlanEntry(plan, '2026-10-05', B, 'interruption');
        putPlanEntry(plan, '2026-10-05', A, 'interruption');
        expect(plan['2026-10-05']).toEqual([{ task: A, origin: 'planned' }, { task: B, origin: 'interruption', result: 'worked' }]);
        expect(readPlan(`2026-10-05:\n    - task: ${C}\n      origin: planned\n`, '2026-10')['2026-10-05'][0].task).toBe(C);
    });
    it('refuses malformed data before any rewrite can drop it', () => {
        for (const text of [
            '2026-02-30: []', '2026-11-01: []', '2026-10-05: nope', '- task: bad',
            `2026-10-05:\n    - task: ${A}\n      origin: planned\n      result: null`,
            `2026-10-05:\n    - task: ${A}\n      origin: planned\n      extra: data`,
            `2026-10-05:\n    - task: ${A}\n      origin: planned\n    - task: ${A}\n      origin: planned`,
        ]) {
            expect(() => readPlan(text, '2026-10'), text).toThrow();
        }
    });
    it('collects only unrecorded open tasks and leaves past records as history', () => {
        const plans: Record<string, MonthPlan> = {
            '2026-09': { '2026-09-30': [{ task: A, origin: 'planned' }, { task: B, origin: 'planned' }, { task: C, origin: 'planned' }] },
            '2026-10': { '2026-10-01': [{ task: A, origin: 'planned' }], '2026-10-04': [{ task: A, origin: 'interruption', result: 'worked' }] },
        };
        const status = (uuid: string) => uuid === A ? 'todo' : uuid === B ? 'done' : undefined;
        const changed = collectUndone(plans, '2026-10-04', status);
        expect([...changed].sort()).toEqual(['2026-09', '2026-10']);
        expect(plans['2026-09']['2026-09-30']).toEqual([{ task: A, origin: 'planned', result: 'missed' }, { task: B, origin: 'planned' }, { task: C, origin: 'planned' }]);
        expect(plans['2026-10']['2026-10-04']).toEqual([{ task: A, origin: 'interruption', result: 'worked' }]);
        expect(collectUndone(plans, '2026-10-04', status).size).toBe(0);
    });
});
