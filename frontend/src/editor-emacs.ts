import { EmacsHandler, emacs } from '@replit/codemirror-emacs';

// The keys the bindings name by what they type without Shift on a US keyboard, by what they type
// with it: `S-C--` is Ctrl+_.
const UNSHIFTED: Record<string, string> = { '<': ',', '>': '.', '?': '/', '_': '-', '%': '5', '@': '2' };

// The key an event is of, as `getKey` below takes a key's place on the keyboard.
function typedKey({ key, keyCode, shiftKey }: KeyboardEvent): string {
    if (key === ' ') {
        return 'Space';
    }
    // One that types nothing is named, much as its place is.
    if (key.length > 1) {
        return key;
    }
    if (/^[!-~]$/.test(key)) {
        return (shiftKey ? UNSHIFTED[key] : undefined) ?? key;
    }
    // A letter of another script, or what Option makes of one on a Mac. The browser still gives the
    // Latin letter or the digit the key is taken for in a shortcut.
    const taken = String.fromCharCode(keyCode);
    return /^[A-Z0-9]$/.test(taken) ? taken : key;
}

// The package goes by where a key is on the keyboard, which is what it types on a US layout alone:
// on Dvorak, Ctrl+B moved down a line, as the key engraved N.
const keyByPlace = EmacsHandler.getKey;
EmacsHandler.getKey = (event) => {
    const { key, ctrlKey, metaKey, altKey, shiftKey } = event;
    return keyByPlace({ code: typedKey(event), key, ctrlKey, metaKey, altKey, shiftKey } as KeyboardEvent);
};

export { emacs };
