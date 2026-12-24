import YAML from 'yaml';
import { describe, expect, it } from 'vitest';

import refusedLetters from '../../fixtures/frontmatter/refused-letters.json';
import cases from '../../fixtures/frontmatter/unread.json';
import { MORIED_SCALARS } from '@/frontmatter';
import { frontmatterSpan } from '@/frontmatter-place';
import { controlCharacters, unlistedKeys, unreadFence } from '@/frontmatter-unread';

const documentOf = (source: string) => YAML.parseDocument(source, { prettyErrors: false, ...MORIED_SCALARS });

function unreadOf(text: string): string[] {
    const fence = unreadFence(text);
    const span = frontmatterSpan(text);
    return [
        ...(fence === null ? [] : [fence]),
        ...(span?.closed === true ? unlistedKeys(documentOf(text.slice(span.from, span.to))) : []),
    ].map(({ message }) => message);
}

// moried's half is `what_is_unread_is_what_the_fixture_says` in `backend/src/tests.rs`.
describe('what is unread, as moried finds it', () => {
    it.each(cases)('says of $name what moried says', ({ text, unread }) => {
        expect(unreadOf(text)).toEqual(unread);
    });
});

describe('unreadFence', () => {
    const marked = (text: string) => {
        const found = unreadFence(text);
        return found === null ? null : text.slice(found.from, found.to);
    };

    it('finds the line at fault', () => {
        expect(marked('---  \ntags: [a]\n---\n')).toBe('---  ');
        expect(marked('---\ntags: [a]\n---\t\n\n---\n')).toBe('---\t');
        expect(marked('---\ntags: [a]\n...\n...\n---\n')).toBe('...');
        expect(marked('\ufeff---\ntags: [a]\n---')).toBe('\ufeff---');
    });
});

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

describe('unlistedKeys', () => {
    // As JavaScript names them, to take away what no reader of the listing meets.
    it('says where each is', () => {
        const source = 'x:\n  - a: 1\n  - { ~: 2, .nan: 3 }\n1: a\n"1": b\n';
        const value = documentOf(source).toJS();
        const found = unlistedKeys(documentOf(source));
        expect(found.map(({ path }) => path)).toEqual([['x', 1, ''], ['x', 1, 'NaN'], undefined]);
        expect(Object.keys(value.x[1])).toEqual(['', 'NaN']);
        // The one whose value is lost.
        expect(found[2].pair.value).toMatchObject({ value: 'a' });
    });
});
