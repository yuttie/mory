import { findNext, findPrevious } from '@codemirror/search';
import type { Extension } from '@codemirror/state';
import { keymap } from '@codemirror/view';
import { EmacsHandler, emacs as emacsBindings } from '@replit/codemirror-emacs';

// The symbols the bindings name by Shift and what their key types without it on a US keyboard:
// `S-C--` is Ctrl+_.
const SHIFTED: Record<string, string> = { '<': ',', '>': '.', '?': '/', '_': '-', '%': '5' };

function typedKey({ key, code, keyCode, altKey }: KeyboardEvent): string {
    if (key === ' ') {
        return 'Space';
    }
    // One that types nothing is named, much as its place is.
    if (key.length > 1 || /^[!-~]$/.test(key)) {
        return key;
    }
    // A letter of another script, or what Option makes of one on a Mac. The browser still gives the
    // Latin letter or the digit the key is taken for in a shortcut.
    const taken = String.fromCharCode(keyCode);
    if (/^[A-Z0-9]$/.test(taken)) {
        return taken;
    }
    // Of a symbol, as the one Option+/ types, only its place is left to go by.
    return altKey ? code : key;
}

// The package goes by where a key is on the keyboard, which is what it types on a US layout alone:
// on Dvorak, Ctrl+B moved down a line, as the key engraved N. It is told what the key types in place
// of where it is.
const keyByPlace = EmacsHandler.getKey;
EmacsHandler.getKey = (event) => {
    const { key, ctrlKey, metaKey, altKey } = event;
    const typed = typedKey(event);
    // A digit keeps the name of its place. After Ctrl+U the package adds one so named to the argument,
    // and takes any name of a single character for text to repeat, which fails there and types it.
    const code = /^\d$/.test(typed) ? `Digit${typed}` : SHIFTED[typed] ?? typed;
    // Another layout has a symbol or a digit with Shift where a US one has it without, or the other way
    // round: on a German one Ctrl+/ is Ctrl+Shift+7.
    const shiftKey = /^[^a-z]$/i.test(typed) ? typed in SHIFTED : event.shiftKey;
    return keyByPlace({ code, key, ctrlKey, metaKey, altKey, shiftKey } as KeyboardEvent);
};

// Ctrl+G gives up a Ctrl+X as it does all else. Not bound after it, the key went on to the editor,
// where it opens the search or goes to the next match.
EmacsHandler.bindKey('C-x C-g', 'keyboardQuit');

// The keys that open the search go on with it from the panel it is typed in. The bindings act in the
// text alone, and left Ctrl+S there to the view, which saved, and Ctrl+R to the browser, which loads
// the page again. After Ctrl+X, which cuts as in any field, Ctrl+S saves there too.
function searchPanelKeys(): Extension {
    let isAfterCtrlX = false;
    return keymap.of([
        {
            key: 'Ctrl-s',
            scope: 'search-panel',
            run: (view) => {
                if (isAfterCtrlX) {
                    return false;
                }
                findNext(view);
                // With nothing found as well.
                return true;
            },
        },
        { key: 'Ctrl-r', scope: 'search-panel', run: findPrevious, preventDefault: true },
        // Last, since it would run ahead of each key listed after it.
        {
            scope: 'search-panel',
            any: (_view, event) => {
                if (event.key !== 'Control') {
                    isAfterCtrlX = event.ctrlKey && event.key.toLowerCase() === 'x';
                }
                return false;
            },
        },
    ]);
}

export function emacs(): Extension {
    return [emacsBindings(), searchPanelKeys()];
}
