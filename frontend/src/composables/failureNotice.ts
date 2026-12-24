import { onUnmounted } from 'vue';

import { useAppStore } from '@/stores/app';

// Tells what failed of what a view or a dialog was asked for: with `show`, where it shows its errors,
// and once its reader has left it, over whatever is shown by then, as they would otherwise take it for
// done. Not for what failed to be read, which is nothing to a reader who has gone.
//
// `lost` is what they had typed, given where nothing holds it any more: the view was left, or the
// editor it was typed in was closed, though the view is there. It is told the second way in either
// case, to be copied, as what a view shows goes by itself after a moment. `view` names a view whose
// messages say nothing of what they are about, which its reader sees while it is there, and `about`
// the task one of them calls "this task", or says "its status" of.
export function useFailureNotice(show: (message: string) => void, view?: string) {
    const appStore = useAppStore();
    let left = false;
    onUnmounted(() => {
        left = true;
    });

    // Where what a view left tells comes from.
    function said(message: string, about?: string): string {
        if (!left || view === undefined) {
            return message;
        }
        return `From the ${view} view, left meanwhile${about === undefined ? '' : `, about "${about}"`}: ${message}`;
    }

    return {
        tellFailure(message: string, lost?: string, about?: string): void {
            if (left || lost !== undefined) {
                appStore.tellLate(said(message, about), lost);
            }
            else {
                show(message);
            }
        },
        isLeft: () => left,
    };
}
