import { describe, expect, it } from 'vitest';

import { range, required, taskDate } from '@/rules';

describe('required', () => {
    it('refuses nothing and blanks, with the message given', () => {
        for (const blank of [null, undefined, '', '   ']) {
            expect(required('Needed.')(blank)).toBe('Needed.');
        }
        expect(required('Needed.')('x')).toBe(true);
        expect(required('Needed.')(0)).toBe(true);
    });
});

describe('taskDate', () => {
    const refused = 'Use a valid YYYY-MM-DD date or a datetime with its UTC offset.';

    it('takes a date as one is written, and passes an empty one', () => {
        for (const written of ['2026-09-27', '2026-09-27 10:00:00+09:00', '2026-09-27 10:00+09:00', '2026-09-27T01:00:00Z']) {
            expect(taskDate(undefined, 'Asia/Tokyo')(written)).toBe(true);
        }
        for (const empty of ['', null, undefined]) {
            expect(taskDate(undefined, 'Asia/Tokyo')(empty)).toBe(true);
        }
    });

    // What `dayjs` read, which moried refuses as a new value: no offset, another layout, a
    // fraction of a second, white space.
    it('refuses another spelling as a new value', () => {
        for (const spelling of ['2026-09-27 10:00', '2026/09/27', '2026-09-27 10:00:00.5+09:00', ' 2026-09-27', 'not a date']) {
            expect(taskDate(undefined, 'Asia/Tokyo')(spelling)).toBe(refused);
            expect(taskDate('2026-09-26 10:00', 'Asia/Tokyo')(spelling)).toBe(refused);
        }
    });

    it('keeps a value the task held, as moried keeps it, while a reader takes it', () => {
        expect(taskDate('2024-03-01 10:00', 'Asia/Tokyo')('2024-03-01 10:00')).toBe(true);
        expect(taskDate('someday', 'Asia/Tokyo')('someday')).toBe(refused);
    });
});

describe('range', () => {
    it('accepts a number within the bounds, inclusive', () => {
        expect(range(1, 5, 'Out.')(1)).toBe(true);
        expect(range(1, 5, 'Out.')(5)).toBe(true);
        expect(range(1, 5, 'Out.')(6)).toBe('Out.');
        expect(range(1, 5, 'Out.')('3')).toBe('Out.');
    });
});
