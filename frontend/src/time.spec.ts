import { describe, expect, it } from 'vitest';
import { nowLocal } from '@/time';

describe('the local time a note writes', () => {
    it('formats local wall clock with seconds and an offset', () => {
        expect(nowLocal()).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}[+-]\d{2}:\d{2}$/);
    });
});
