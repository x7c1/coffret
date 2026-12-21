import { createContext, type CSSProperties } from 'react';

import type { LockReason } from '@coffret/api';

import { PRIMARY } from './Dialog';
import { COLOR } from './theme';

/** What the main area says while the Library is locked, as its heading. */
export const LOCKED_HEADING = 'The Library is locked';

/**
 * The one line under the heading: why the Library locked, and `null` where
 * that is not known, in which case no line is drawn at all.
 *
 * Only a reason the server gave is said (spec: DK-4). The interval is the one
 * the serving process runs with — a setting, not a constant — so it is worded
 * from what was sent: in minutes where it is a whole number of them, which is
 * how it is set, and in seconds otherwise, with the unit singular for 1.
 */
export function lockedLine(reason: LockReason | null): string | null {
  if (reason === null) {
    return null;
  }
  const seconds = reason.idle_seconds;
  const interval = seconds % 60 === 0 ? counted(seconds / 60, 'minute') : counted(seconds, 'second');
  return `Locked after ${interval} without use.`;
}

/** `count` of `unit`, the unit singular for 1. */
function counted(count: number, unit: string): string {
  return `${count} ${unit}${count === 1 ? '' : 's'}`;
}

/**
 * Why the Library is locked, as the explorer host's session answer says it
 * (spec: DK-4), for the screen it draws behind the host.
 *
 * Behind the host the work answer is refused while the Library is locked, so
 * the screen cannot read the reason from it: the page that holds the session
 * asks the host whether the Library is still locked, and provides what it
 * says here. `null` where nobody has said a reason.
 */
export const HostLockReason = createContext<LockReason | null>(null);

/** What the Activity row says while the Library is locked, in place of the summary. */
export const LOCKED = 'Locked';

/** The button that asks for the unlock, wherever it is offered. */
export const UNLOCK = 'Unlock';

/**
 * The unlock the screen offers while the Library is locked: the button,
 * whether a press is still waiting for its answer, and what the last one came
 * to.
 */
export interface UnlockOffer {
  /** Whether a press is waiting for the server's answer. */
  asking: boolean;
  /** What the server answered the last press with, and `null` before any. */
  said: string | null;
  /** What refused the last press, and `null` where none was. */
  refused: string | null;
  /** Presses the button. */
  ask: () => void;
}

/**
 * The main area while the Library is locked, in place of the tree and the
 * details pane: a lock in a tile of the accent's tint, the heading, one line
 * saying why the Library locked where that is known (see {@link lockedLine}),
 * and the one thing to do about it. Where the reason is not known — the page
 * heard of the lock from a refused request, or the server could not say — the
 * line is left out rather than guessed, and the screen is the heading and
 * *Unlock* alone.
 *
 * Drawn in the screen's quiet colours and not in a refusal's: a lock is the
 * Library keeping its files safe while nobody uses it, and nothing went wrong.
 * What the last press came to stands under the button — the server's word
 * to enter the Passphrase in the app's Passphrase window, or, from a
 * server with no window to bring forward, what refused the press, which says
 * to start the server again — so that pressing it is never met with nothing.
 * That refusal is drawn quietly too: it is how this server is unlocked, not a
 * failure of anything.
 */
export function LockedScreen({ unlock, reason }: { unlock: UnlockOffer; reason: LockReason | null }) {
  const line = lockedLine(reason);
  return (
    <section aria-labelledby="locked-heading" style={SCREEN}>
      <span style={TILE}>
        <LockIcon size={24} />
      </span>
      <h2 id="locked-heading" style={HEADING}>
        {LOCKED_HEADING}
      </h2>
      {line !== null && <p style={LINE}>{line}</p>}
      <button
        type="button"
        onClick={unlock.ask}
        disabled={unlock.asking}
        style={{ ...PRIMARY, marginTop: 20, cursor: unlock.asking ? 'default' : 'pointer' }}
      >
        {UNLOCK}
      </button>
      {unlock.refused !== null ? (
        <p style={SAID}>{unlock.refused}</p>
      ) : (
        unlock.said !== null && <p style={SAID}>{unlock.said}</p>
      )}
    </section>
  );
}

/** A padlock, drawn in `currentColor`. */
export function LockIcon({ size }: { size: number }) {
  return (
    <svg
      aria-hidden="true"
      focusable="false"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      style={{ display: 'block' }}
    >
      <rect x={4} y={11} width={16} height={10} rx={2} />
      <path d="M8 11V7a4 4 0 0 1 8 0v4" />
    </svg>
  );
}

const SCREEN: CSSProperties = {
  flex: 1,
  minHeight: 0,
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'center',
  justifyContent: 'center',
  padding: 24,
  textAlign: 'center',
};

/** The round tile the lock stands in. */
const TILE: CSSProperties = {
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  width: 56,
  height: 56,
  borderRadius: '50%',
  background: COLOR.accentTint,
  color: COLOR.accent,
};

const HEADING: CSSProperties = {
  margin: '16px 0 0',
  fontSize: 18,
  fontWeight: 600,
  color: COLOR.text,
};

/** Why the Library locked, under the heading. */
const LINE: CSSProperties = {
  margin: '8px 0 0',
  fontSize: 14,
  lineHeight: 1.5,
  color: COLOR.dim,
};

/** What the last press came to, under the button. */
const SAID: CSSProperties = {
  margin: '12px 0 0',
  maxWidth: 480,
  fontSize: 13,
  color: COLOR.dim,
};
