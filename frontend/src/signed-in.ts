import axios from 'axios';

/// The session `whileSignedIn` asks in: the app's, which the app store provides. It is given rather
/// than imported, since that store uses the files store, whose writes are asked for through here.
export interface Session {
    /// The token requests are made with, or `null` until the reader has logged in.
    token: () => string | null;
    /// Has the reader log in, unless they are being asked to already, and settles once they have.
    renew: () => Promise<void>;
}

let session: Session | null = null;

export function provideSession(provided: Session | null): void {
    session = provided;
}

/// What `ask` asks of moried, asked again after a login where the session had expired.
///
/// For what the reader has asked to have done, a save above all: refused with 401 it was not done, and
/// a view told of the failure could only have them ask for it again. moried refuses so before it
/// reads anything of the request, so asking again does nothing twice. What changed elsewhere before
/// the login meets the write as it would one made from a view not yet showing it. A save, a change of
/// a task and a new file name a version, or a path nothing is at yet, and are refused where that no
/// longer holds. A move, a rename and a change of the day plans name none: they are made of what
/// moried holds by then, or refused where what they change is gone. A deletion from the Files view
/// takes the file as it is by then, and the default settings replace the ones there.
///
/// Not for what is asked in the background, as a task's assessment is while its title is typed: the
/// login would take the focus, and with it the keys, from what is being written.
export async function whileSignedIn<T>(ask: () => Promise<T>): Promise<T> {
    for (;;) {
        const token = session?.token();
        try {
            return await ask();
        }
        catch (error) {
            if (session === null || !axios.isAxiosError(error) || error.response?.status !== 401) {
                throw error;
            }
            // Logged in again meanwhile, here or in another tab, the reader is not asked once more.
            const now = session.token();
            if (now === null || now === token) {
                await session.renew();
            }
        }
    }
}
