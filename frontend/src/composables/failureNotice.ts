import { onUnmounted } from 'vue';

import { useAppStore } from '@/stores/app';

// Tells what failed of what a view or a dialog was asked for: with `show`, where it shows its errors,
// and once its reader has left it, over whatever is shown by then, as they would otherwise take it for
// done. `content` is what they had typed and would lose with the view. Not for what failed to be read,
// which is nothing to a reader who has gone.
export function useFailureNotice(show: (message: string) => void) {
    const appStore = useAppStore();
    let left = false;
    onUnmounted(() => {
        left = true;
    });

    return {
        tellFailure(message: string, content?: string): void {
            if (left) {
                appStore.lateAnswers.push({ message, content });
            }
            else {
                show(message);
            }
        },
        isLeft: () => left,
    };
}
