import { describe, expect, it } from 'vitest';

import refusedLetters from '../../fixtures/frontmatter/refused-letters.json';
import { controlCharacters } from '@/frontmatter-unread';

describe('controlCharacters', () => {
    // moried's half is `the_letters_no_frontmatter_is_read_with_are_the_fixtures` in
    // `backend/src/tests.rs`.
    it('finds the letters moried reads no frontmatter with, and no other', () => {
        const refused = refusedLetters.map((range) => range.map((code) => parseInt(code, 16)));
        const isRefused = (code: number) => refused.some(([first, last]) => first <= code && code <= last);
        const codes = Array.from({ length: 0x20000 }, (_, code) => code).filter((code) => code < 0xD800 || code > 0xDFFF);
        expect(codes.filter((code) => controlCharacters(String.fromCodePoint(code)).length > 0)).toEqual(codes.filter(isRefused));
    });

    it('says where each is, and which', () => {
        expect(controlCharacters('tags: [a\u0007b,\u0080]').map(({ from, message }) => [from, message.slice(0, 51)])).toEqual([
            [8, 'Control characters are not allowed: this is U+0007,'],
            [11, 'Control characters are not allowed: this is U+0080,'],
        ]);
    });
});
