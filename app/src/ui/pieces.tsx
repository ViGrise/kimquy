import type { Status } from '../api/types';
import type { Tone } from './kit';

export interface Health {
  tone: Tone;
  text: string;
  /** More holders that would put every piece on a machine of its own. */
  missing: number;
}

/** What a catalog's status means, in a few words. */
export function health(status: Status): Health {
  const giving = status.holders.filter((h) => h.space > 0 && h.standing !== 'lost').length;
  const missing = Math.max(0, status.piecesPerGroup - giving);
  const { weakest } = status;
  if (status.files === 0) return { tone: 'quiet', text: 'No files yet', missing: 0 };
  if (!weakest) return { tone: 'quiet', text: 'Not known yet', missing };
  if (weakest.live < weakest.needed) return { tone: 'bad', text: 'Files at risk', missing };
  if (missing > 0) {
    const few = weakest.live < status.piecesPerGroup * 0.75;
    const text = `Needs ${missing} ${missing === 1 ? 'holder' : 'holders'}`;
    return { tone: few ? 'bad' : 'warn', text, missing };
  }
  if (status.belowTarget > 0) return { tone: 'warn', text: 'Rebuilding', missing };
  return { tone: 'good', text: 'Healthy', missing };
}

const FILLS: Record<Tone, string> = {
  good: 'bg-forest-500',
  warn: 'bg-warn',
  bad: 'bg-bad',
  quiet: 'bg-muted',
};

/** Live pieces of the weakest file, with a line at the number to keep. */
export function PieceBar({ status, tone }: { status: Status; tone: Tone }) {
  const all = status.piecesPerGroup;
  const weakest = status.weakest;
  if (!weakest || all === 0) return null;
  const label = `${weakest.live} of ${all} pieces live, ${weakest.target} to keep`;
  return (
    <div role="img" aria-label={label} className="relative flex h-2.5 gap-px">
      {Array.from({ length: all }, (_, i) => (
        <span
          // The pieces are told apart by their place alone.
          // biome-ignore lint/suspicious/noArrayIndexKey: the list never reorders
          key={i}
          className={`flex-1 ${i < weakest.live ? FILLS[tone] : 'bg-empty'}`}
        />
      ))}
      {weakest.target < all && (
        <span
          className="absolute -inset-y-1 -ml-px w-0.5 bg-ink"
          style={{ left: `${(weakest.target / all) * 100}%` }}
        />
      )}
    </div>
  );
}

/** Each piece of the weakest file as a square, on a dark ground. */
export function PieceGrid({ live, all }: { live: number; all: number }) {
  return (
    <div
      role="img"
      aria-label={`${live} of ${all} pieces live`}
      className="grid grid-cols-20 gap-1 max-lg:grid-cols-10"
    >
      {Array.from({ length: all }, (_, i) => (
        <span
          // biome-ignore lint/suspicious/noArrayIndexKey: the list never reorders
          key={i}
          className={`h-6 ${i < live ? 'bg-mint-200' : 'border border-dashed border-[#6f9a7e]'}`}
        />
      ))}
    </div>
  );
}
