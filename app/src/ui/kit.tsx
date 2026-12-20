import {
  type ButtonHTMLAttributes,
  type InputHTMLAttributes,
  type ReactNode,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react';
import { Icon } from './icons';

type Look = 'main' | 'plain' | 'danger';

const LOOKS: Record<Look, string> = {
  main: 'bg-forest-800 text-white hover:bg-forest-900',
  plain: 'border border-line-strong bg-white text-forest-800 hover:bg-mint-100',
  danger: 'border border-bad bg-white text-bad-ink hover:bg-bad-soft',
};

export const buttonClass = (look: Look = 'plain') =>
  `inline-flex min-h-control items-center justify-center px-3 text-sm font-semibold whitespace-nowrap transition-colors disabled:opacity-55 ${LOOKS[look]}`;

export function Button({
  look,
  className = '',
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & { look?: Look }) {
  return <button type="button" {...rest} className={`${buttonClass(look)} ${className}`} />;
}

/** A button that waits for what it started, and tells what went wrong. */
export function ActionButton({
  action,
  children,
  look,
  disabled,
}: {
  action: () => Promise<unknown>;
  children: ReactNode;
  look?: Look;
  disabled?: boolean;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  return (
    <span className="inline-flex flex-col gap-1">
      <Button
        look={look}
        disabled={disabled || busy}
        aria-busy={busy}
        onClick={async () => {
          setBusy(true);
          setError(undefined);
          try {
            await action();
          } catch (e) {
            setError((e as Error).message);
          } finally {
            setBusy(false);
          }
        }}
      >
        {children}
      </Button>
      {error && <Problem>{error}</Problem>}
    </span>
  );
}

export function Problem({ children }: { children: ReactNode }) {
  return (
    <p role="alert" className="m-0 max-w-prose text-sm text-bad-ink">
      {children}
    </p>
  );
}

export function Panel({ children, className = '' }: { children: ReactNode; className?: string }) {
  return (
    <section className={`min-w-0 border border-line bg-white p-3.5 ${className}`}>
      {children}
    </section>
  );
}

export function PanelTitle({ children, note }: { children: ReactNode; note?: ReactNode }) {
  return (
    <div className="mb-2.5">
      <h2 className="font-display text-lg leading-snug font-bold">{children}</h2>
      {note && <p className="text-sm text-muted">{note}</p>}
    </div>
  );
}

export type Tone = 'good' | 'warn' | 'bad' | 'quiet';

const PILLS: Record<Tone, string> = {
  good: 'bg-mint-100 text-forest-600',
  warn: 'bg-warn-soft text-warn-ink',
  bad: 'bg-bad-soft text-bad-ink',
  quiet: 'bg-empty text-muted',
};

export function Pill({ tone, children }: { tone: Tone; children: ReactNode }) {
  return (
    <span
      className={`inline-flex items-center px-1.5 py-0.5 text-xs leading-tight font-semibold whitespace-nowrap ${PILLS[tone]}`}
    >
      {children}
    </span>
  );
}

const NOTES: Record<'warn' | 'bad' | 'good', string> = {
  warn: 'border-warn bg-warn-soft text-warn-ink',
  bad: 'border-bad bg-bad-soft text-bad-ink',
  good: 'border-forest-500 bg-mint-100 text-forest-800',
};

export function Note({
  tone,
  title,
  children,
}: {
  tone: 'warn' | 'bad' | 'good';
  title: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className={`flex flex-col gap-1.5 border-l-3 px-3 py-2.5 ${NOTES[tone]}`}>
      <strong className="font-bold">{title}</strong>
      {children}
    </div>
  );
}

export function Toggle({
  label,
  note,
  on,
  change,
}: {
  label: string;
  note?: string;
  on: boolean;
  change: (on: boolean) => void;
}) {
  const id = useId();
  return (
    <div className="flex items-center justify-between gap-4 border-b border-line-soft py-1.5 last:border-0">
      <div>
        <strong id={id} className="block font-semibold">
          {label}
        </strong>
        {note && <span className="text-sm text-muted">{note}</span>}
      </div>
      <Switch labelledBy={id} on={on} change={change} />
    </div>
  );
}

/** An on and off switch, named by the element with the id `labelledBy`. */
export function Switch({
  id,
  labelledBy,
  on,
  change,
}: {
  id?: string;
  labelledBy: string;
  on: boolean;
  change: (on: boolean) => void;
}) {
  return (
    <button
      id={id}
      type="button"
      role="switch"
      aria-checked={on}
      aria-labelledby={labelledBy}
      onClick={() => change(!on)}
      className="grid h-control w-9 shrink-0 place-items-center"
    >
      <span
        className={`flex h-[18px] w-8 p-0.5 transition-colors ${on ? 'justify-end bg-forest-500' : 'justify-start bg-[#93a398]'}`}
      >
        <span className="size-3.5 bg-white" />
      </span>
    </button>
  );
}

const INPUT =
  'min-h-control w-full appearance-none border border-line-strong bg-white px-2.5 text-base placeholder:text-muted';

export function Field({
  label,
  note,
  ...input
}: InputHTMLAttributes<HTMLInputElement> & { label: string; note?: string }) {
  const id = useId();
  return (
    <div className="flex min-w-0 flex-1 flex-col gap-1">
      <label htmlFor={id} className="text-sm font-semibold">
        {label}
      </label>
      <input id={id} autoComplete="off" spellCheck={false} {...input} className={INPUT} />
      {note && <span className="text-sm text-muted">{note}</span>}
    </div>
  );
}

export function Choice({
  label,
  value,
  options,
  change,
}: {
  label: string;
  value: string;
  options: [value: string, text: string][];
  change: (value: string) => void;
}) {
  const id = useId();
  return (
    <div className="flex min-w-0 flex-1 flex-col gap-1">
      <label htmlFor={id} className="text-sm font-semibold">
        {label}
      </label>
      <select
        id={id}
        value={value}
        onChange={(e) => change(e.target.value)}
        className={`${INPUT} select`}
      >
        {options.map(([option, text]) => (
          <option key={option} value={option}>
            {text}
          </option>
        ))}
      </select>
    </div>
  );
}

export function Dialog({
  title,
  close,
  children,
}: {
  title: string;
  close: () => void;
  children: ReactNode;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => {
    const shown = dialog.current;
    shown?.showModal?.();
    // showModal focuses the first control, the close button; start at the
    // first field instead, or at the dialog itself when it has none.
    const field = shown?.querySelector<HTMLElement>(
      'input:not([type="hidden"], [disabled], [readonly]), select:not([disabled]), textarea:not([disabled])',
    );
    (field ?? shown)?.focus();
    return () => shown?.close?.();
  }, []);
  return (
    <dialog
      ref={dialog}
      tabIndex={-1}
      aria-labelledby={id}
      onCancel={(e) => {
        e.preventDefault();
        close();
      }}
      className="m-auto w-[min(500px,calc(100vw-32px))] bg-white p-4 text-ink backdrop:bg-forest-950/55"
    >
      <div className="mb-3 flex items-center justify-between gap-4">
        <h2 id={id} className="font-display text-xl font-bold tracking-tight">
          {title}
        </h2>
        <button
          type="button"
          aria-label="Close"
          onClick={close}
          className="-my-1 -mr-1.5 grid size-control place-items-center text-muted hover:bg-paper"
        >
          <Icon name="close" size={16} />
        </button>
      </div>
      {children}
    </dialog>
  );
}

export function Page({
  title,
  note,
  actions,
  back,
  children,
}: {
  title: string;
  note?: ReactNode;
  actions?: ReactNode;
  back?: { href: string; text: string };
  children: ReactNode;
}) {
  return (
    <main className="flex min-w-0 flex-1 flex-col gap-2.5 overflow-y-auto px-5 pt-4 pb-5">
      <header data-tauri-drag-region className="flex flex-wrap items-end justify-between gap-3">
        <div data-tauri-drag-region className="min-w-0">
          {back && (
            <a
              href={back.href}
              className="inline-flex min-h-6 items-center gap-1 text-sm font-semibold text-forest-600"
            >
              <Icon name="back" size={14} />
              {back.text}
            </a>
          )}
          <h1
            data-tauri-drag-region
            className="font-display text-2xl leading-tight font-bold tracking-[-0.4px] wrap-anywhere"
          >
            {title}
          </h1>
          {note && (
            <p data-tauri-drag-region className="text-sm text-muted">
              {note}
            </p>
          )}
        </div>
        <div className="flex flex-wrap gap-1.5">{actions}</div>
      </header>
      {children}
    </main>
  );
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="flex flex-col items-start gap-2 py-1">
      <strong className="font-display text-lg font-bold">{title}</strong>
      {children}
    </div>
  );
}

export const th =
  'border-b border-[#cfdcd2] px-2 py-1.5 text-left text-xs font-semibold text-muted whitespace-nowrap';
export const td = 'border-b border-line-soft px-2 py-1 align-middle h-[34px]';

export function Table({ children, minWidth }: { children: ReactNode; minWidth: number }) {
  return (
    <div className="overflow-x-auto">
      <table
        className="w-full border-separate border-spacing-0 [&_tbody_tr:last-child>*]:border-b-0 [&_tr>*:first-child]:pl-0 [&_tr>*:last-child]:pr-0"
        style={{ minWidth }}
      >
        {children}
      </table>
    </div>
  );
}
