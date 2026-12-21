import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import { LOCKED_HEADING, LockedScreen, UNLOCK, type UnlockOffer } from './Locked';
import { COLOR } from './theme';

afterEach(cleanup);

function offer(over: Partial<UnlockOffer> = {}): UnlockOffer {
  return { asking: false, said: null, refused: null, ask: vi.fn(), ...over };
}

/** An idle lock after `minutes`, as the server says it. */
function idle(minutes: number) {
  return { cause: 'idle' as const, idle_seconds: minutes * 60 };
}

// The locked state: a heading, one line saying why the Library locked, and the
// one button — drawn quietly, with nothing in a refusal's colour.
//
// DK-4: the line names the idle interval the server runs with, which is a
// setting: 30 minutes by default, and whatever the device was given otherwise.
it('says the Library locked after the idle interval, in one line, with Unlock under it', () => {
  const unlock = offer();
  render(<LockedScreen unlock={unlock} reason={idle(30)} />);

  const section = screen.getByRole('heading', { name: LOCKED_HEADING }).closest('section');
  expect(screen.getByRole('heading', { name: LOCKED_HEADING }).style.fontSize).toBe('18px');
  const line = screen.getByText('Locked after 30 minutes without use.');
  expect(line.style.color).toBe(COLOR.dim);
  expect(section?.querySelectorAll('p')).toHaveLength(1);
  fireEvent.click(screen.getByRole('button', { name: UNLOCK }));
  expect(unlock.ask).toHaveBeenCalledTimes(1);
  expect(document.body.innerHTML).not.toContain(COLOR.refused);
  expect(document.body.textContent).not.toMatch(/\btab\b/i);
});

// DK-4: the interval is the one configured, worded for what it is.
it('names the interval the server runs with, singular for one minute', () => {
  render(<LockedScreen unlock={offer()} reason={idle(1)} />);
  expect(screen.getByText('Locked after 1 minute without use.')).toBeTruthy();
  cleanup();

  render(<LockedScreen unlock={offer()} reason={idle(45)} />);
  expect(screen.getByText('Locked after 45 minutes without use.')).toBeTruthy();
  cleanup();

  render(<LockedScreen unlock={offer()} reason={{ cause: 'idle', idle_seconds: 90 }} />);
  expect(screen.getByText('Locked after 90 seconds without use.')).toBeTruthy();
});

// DK-4: a lock whose cause is not known says none — the heading and Unlock
// alone, since a wrong reason is worse than no reason.
it('draws no reason line where the reason is not known', () => {
  render(<LockedScreen unlock={offer()} reason={null} />);

  const section = screen.getByRole('heading', { name: LOCKED_HEADING }).closest('section');
  expect(section?.querySelectorAll('p')).toHaveLength(0);
  expect(section?.textContent).toBe(`${LOCKED_HEADING}${UNLOCK}`);
  expect(screen.getByRole('button', { name: UNLOCK })).toBeTruthy();
});

// What the ask came to stands under it, so that a server with no window to
// bring forward says where to unlock instead of the screen looping.
it('says what the last unlock came to, the refusal over the answer', () => {
  render(<LockedScreen reason={null} unlock={offer({ said: 'the Passphrase window is open on the desktop' })} />);
  expect(screen.getByText('the Passphrase window is open on the desktop')).toBeTruthy();
  cleanup();

  render(<LockedScreen reason={null} unlock={offer({ said: 'asked', refused: 'this server has no window — run `coffret unlock`' })} />);
  expect(screen.getByText('this server has no window — run `coffret unlock`').style.color).toBe(COLOR.dim);
  expect(screen.queryByText('asked')).toBeNull();
  expect(document.body.innerHTML).not.toContain(COLOR.refused);
});

// A press still waiting for its answer is not pressed again.
it('holds Unlock while a press is waiting', () => {
  render(<LockedScreen reason={null} unlock={offer({ asking: true })} />);
  expect((screen.getByRole('button', { name: UNLOCK }) as HTMLButtonElement).disabled).toBe(true);
});
