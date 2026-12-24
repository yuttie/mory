import { cursorLineDown } from '@codemirror/commands';
import type { EditorView } from '@codemirror/view';
import { EmacsHandler, emacsKeys } from '@replit/codemirror-emacs';
import { describe, expect, it } from 'vitest';

import '@/editor-emacs';

// What the browser says of a key: what it types, where it is, and the keys held with it.
function keydown(held: string, key: string, code: string, keyCode = key.toUpperCase().charCodeAt(0)): KeyboardEvent {
    return {
        key, code, keyCode,
        ctrlKey: held.includes('C'), altKey: held.includes('M'), shiftKey: held.includes('S'), metaKey: false,
    } as KeyboardEvent;
}

function press(...pressed: Parameters<typeof keydown>): string {
    const [name, modifier] = EmacsHandler.getKey(keydown(...pressed));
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
    });

    it('are the symbols typed, whether or not the layout has them with Shift', () => {
        // German: / is Shift+7, ; is Shift+, and < has a key of its own.
        expect(press('CS', '/', 'Digit7', 55)).toBe('C-/');
        expect(press('CS', '?', 'Minus', 219)).toBe('C-S-/');
        expect(press('MS', ';', 'Comma', 188)).toBe('M-;');
        expect(press('M', '<', 'IntlBackslash', 226)).toBe('M-S-,');
        expect(press('MS', '>', 'IntlBackslash', 226)).toBe('M-S-.');
        // French: _ and - are 8 and 6, and the digits take Shift.
        expect(press('C', '_', 'Digit8', 56)).toBe('C-S--');
        expect(press('C', '-', 'Digit6', 54)).toBe('C--');
        expect(press('CS', '5', 'Digit5', 53)).toBe('C-Digit5');
        // Japanese, and US.
        expect(press('M', '@', 'BracketLeft', 192)).toBe('M-@');
        expect(press('MS', '@', 'Digit2', 50)).toBe('M-@');
    });

    it('are the Latin ones where the layout types another script, or Option another character', () => {
        expect(press('C', 'и', 'KeyB', 66)).toBe('C-b');
        expect(press('M', 'ƒ', 'KeyF', 70)).toBe('M-f');
        expect(press('', 'и', 'KeyB', 66)).toBe('b');
        // Option+/ on a Mac.
        expect(press('M', '÷', 'Slash', 191)).toBe('M-/');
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

    // Ctrl+U 1 5 Ctrl+N goes down fifteen lines. The package takes a name of one character for text,
    // which ends the argument.
    it('add a digit typed after Ctrl+U to the argument', () => {
        // The last as a French keyboard types one.
        for (const [held, code] of [['', 'Digit5'], ['', 'Numpad5'], ['S', 'Digit5']]) {
            const handler = new EmacsHandler({} as EditorView);
            const find = (...pressed: Parameters<typeof keydown>) => handler.findCommand(EmacsHandler.getKey(keydown(...pressed)));
            find('C', 'u', 'KeyU');
            expect(find('', '1', 'Digit1')).toEqual({ command: 'null' });
            expect(find(held, '5', code)).toEqual({ command: 'null' });
            expect(find('C', 'n', 'KeyN')).toMatchObject({ args: [cursorLineDown, expect.anything()], count: 15 });
        }
    });

    // The bindings leave a key they do not know after Ctrl+X to the editor, whose Ctrl+G searches.
    it('give up a Ctrl+X with Ctrl+G', () => {
        const handler = new EmacsHandler({} as EditorView);
        handler.findCommand(EmacsHandler.getKey(keydown('C', 'x', 'KeyX')));
        expect(handler.findCommand(EmacsHandler.getKey(keydown('C', 'g', 'KeyG')))).toMatchObject({ command: EmacsHandler.commands.keyboardQuit });
        expect(handler.$data.keyChain).toBe('');
    });

    // Those of one key with modifiers, each as a US keyboard sends it.
    it('reach every binding there is', () => {
        const shifted: Record<string, string> = { ',': '<', '.': '>', '/': '?', '-': '_', '5': '%' };
        const named: Record<string, string> = { Up: 'ArrowUp', Down: 'ArrowDown', Left: 'ArrowLeft', Right: 'ArrowRight', Return: 'Enter', Esc: 'Escape', Space: ' ' };
        for (const binding of Object.keys(emacsKeys).flatMap((keys) => keys.split('|')).filter((keys) => !keys.includes(' '))) {
            // Alt+@, which is bound by that name too.
            if (binding === 'M-S-2') {
                continue;
            }
            const parts = binding.split(/-(?=.)/);
            const key = parts.pop()!;
            const held = parts.join('');
            const typed = held.includes('S') && key.length === 1 ? shifted[key] ?? key.toUpperCase() : named[key] ?? key;
            expect(press(held, typed, 'Unknown', 0), binding).toBe([...[...parts].sort(), key].join('-'));
        }
    });
});
