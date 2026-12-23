import { EmacsHandler, emacsKeys } from '@replit/codemirror-emacs';
import { describe, expect, it } from 'vitest';

import '@/editor-emacs';

// What the browser says of a key: what it types, where it is, and the keys held with it.
function press(held: string, key: string, code: string, keyCode = key.toUpperCase().charCodeAt(0)): string {
    const [name, modifier] = EmacsHandler.getKey({
        key, code, keyCode,
        ctrlKey: held.includes('C'), altKey: held.includes('M'), shiftKey: held.includes('S'), metaKey: false,
    } as KeyboardEvent);
    return `${modifier}${name}`;
}

describe('the keys of the Emacs bindings', () => {
    it('are the letters typed, not the ones engraved', () => {
        // Dvorak, by the keys engraved N, B, S and [.
        expect(press('C', 'b', 'KeyN')).toBe('C-b');
        expect(press('C', 'x', 'KeyB')).toBe('C-x');
        expect(press('C', 'o', 'KeyS')).toBe('C-o');
        expect(press('M', '/', 'BracketLeft', 191)).toBe('M-/');
        // The same letters on a US layout.
        expect(press('C', 'b', 'KeyB')).toBe('C-b');
        expect(press('M', '/', 'Slash', 191)).toBe('M-/');
    });

    it('are the same with Caps Lock, and with Shift are named with it', () => {
        expect(press('C', 'B', 'KeyB')).toBe('C-b');
        expect(press('CS', 'B', 'KeyB')).toBe('C-S-b');
        expect(press('CS', '_', 'Minus', 189)).toBe('C-S--');
        expect(press('CS', '?', 'Slash', 191)).toBe('C-S-/');
        expect(press('MS', '<', 'Comma', 188)).toBe('M-S-,');
        expect(press('MS', '%', 'Digit5', 53)).toBe('M-S-5');
        // On a Japanese keyboard, where it takes no Shift.
        expect(press('M', '@', 'BracketLeft', 192)).toBe('M-@');
    });

    it('are the Latin ones where the layout types another script, or Option another character', () => {
        expect(press('C', 'и', 'KeyB', 66)).toBe('C-b');
        expect(press('M', 'ƒ', 'KeyF', 70)).toBe('M-f');
        expect(press('', 'и', 'KeyB', 66)).toBe('b');
    });

    it('are named as before where they type nothing', () => {
        for (const [key, code, name] of [
            ['ArrowUp', 'ArrowUp', 'Up'], ['ArrowLeft', 'Numpad4', 'Left'], ['Enter', 'NumpadEnter', 'Return'], ['Escape', 'Escape', 'Esc'],
            [' ', 'Space', 'Space'], ['Backspace', 'Backspace', 'Backspace'], ['Delete', 'Delete', 'Delete'], ['Home', 'Home', 'Home'], ['PageDown', 'PageDown', 'PageDown'],
        ]) {
            expect(press('C', key, code, 0)).toBe(`C-${name}`);
        }
        expect(press('C', 'Control', 'ControlLeft', 17)).toBe('');
    });

    // Those of one key with modifiers, each as a US keyboard sends it.
    it('reach every binding there is', () => {
        const shifted: Record<string, string> = { ',': '<', '.': '>', '/': '?', '-': '_', '5': '%', '2': '@' };
        const named: Record<string, string> = { Up: 'ArrowUp', Down: 'ArrowDown', Left: 'ArrowLeft', Right: 'ArrowRight', Return: 'Enter', Esc: 'Escape', Space: ' ' };
        for (const binding of Object.keys(emacsKeys).flatMap((keys) => keys.split('|')).filter((keys) => !keys.includes(' '))) {
            const parts = binding.split(/-(?=.)/);
            const key = parts.pop()!;
            const held = parts.join('');
            const typed = held.includes('S') && key.length === 1 ? shifted[key] ?? key.toUpperCase() : named[key] ?? key;
            expect(press(held, typed, 'Unknown', 0), binding).toBe([...[...parts].sort(), key].join('-'));
        }
    });
});
