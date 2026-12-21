import { authUrl, requested, requestedJson } from './request';
import { lockReasonOf, type LibraryState, type LockReason } from './work';

/**
 * What an exchange of a launch ticket answers with — `POST /auth/launch`
 * (spec: LA-16).
 */
export interface Launched {
  /** The browser token, for every request this page makes from now on. */
  token: string;
  /** How many seconds it is good for; nothing extends it (spec: LA-18). */
  expires_in: number;
  /**
   * The host's generation it belongs to: public, admitting nothing, and what a
   * page tells one generation's token from the next one's by.
   */
  instance_id: string;
}

/** What the host says of a session — `GET /auth/session` (spec: LA-16). */
export interface SessionStanding {
  /** How many seconds are left of it. */
  expires_in: number;
  /** Whether the Library behind the host is locked. */
  library: LibraryState;
  /**
   * Why it is locked, while it is and where the server behind the host knows,
   * and `null` otherwise (spec: DK-4) — what the work answer would say, which
   * the host does not forward while the Library is locked.
   */
  lock: LockReason | null;
}

/**
 * Exchanges a launch ticket for a browser token, spending the ticket
 * (spec: LA-16, LA-17).
 *
 * The ticket travels in `Authorization` and nowhere else, and the body is the
 * empty JSON object the route takes. A refusal is the caller's to read: there
 * was no session for it to end.
 */
export function launch(ticket: string, signal?: AbortSignal): Promise<Launched> {
  return requestedJson<Launched>(authUrl('launch'), {
    signal,
    method: 'POST',
    body: '{}',
    contentType: 'application/json',
    authorization: `Launch ${ticket}`,
  });
}

/**
 * Asks whether `token` still stands, and whether the Library is locked.
 *
 * And, while it is locked, why where that is known: a reason this client does
 * not know is read as none (spec: DK-4).
 *
 * Answered by the host and never by the server, so asking it keeps nothing
 * unlocked (spec: DK-4): it is what a page whose Library locked asks until it
 * is unlocked again, rather than anything under `/api`. A refusal is the
 * caller's to read, since the token asked about may not be the one held.
 */
export async function checkSession(token: string, signal?: AbortSignal): Promise<SessionStanding> {
  const sent = await requestedJson<{ expires_in: number; library: LibraryState; lock?: unknown }>(
    authUrl('session'),
    { signal, authorization: `Bearer ${token}` },
  );
  return {
    expires_in: sent.expires_in,
    library: sent.library,
    // Narrowed as the work answer's is, and only where the state says locked.
    lock: sent.library === 'locked' ? lockReasonOf(sent.lock) : null,
  };
}

/**
 * Revokes the session `token` stands for, and no other (spec: LA-16): what a
 * page does with the token it held before, once a renewal has given it a new
 * one, so that the session it leaves takes none of the host's places.
 *
 * Asked with `token` in `Authorization` rather than the held token, so a
 * refusal is the caller's to read and ends no session by itself.
 */
export async function revokeSession(token: string, signal?: AbortSignal): Promise<void> {
  await requested(authUrl('session/revoke'), {
    signal,
    method: 'POST',
    authorization: `Bearer ${token}`,
  });
}
