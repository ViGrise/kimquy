import { getCurrentWindow } from '@tauri-apps/api/window';

/** Whether the page runs in the desktop app's own window, not in a browser. */
export function inDesktopWindow(): boolean {
  return '__TAURI_INTERNALS__' in window;
}

/** How the desktop window draws its title bar. */
export type WindowFrame = 'overlay' | 'custom' | 'native';

/**
 * The frame of the desktop window on this system. macOS keeps its own window
 * buttons over the app; Windows has no system title bar, so the app draws its
 * buttons; Linux keeps the system frame, which window managers need to resize
 * and snap the window.
 */
export function windowFrame(): WindowFrame {
  if (!inDesktopWindow()) return 'native';
  const platform = navigator.userAgent;
  if (platform.includes('Mac')) return 'overlay';
  if (platform.includes('Windows')) return 'custom';
  return 'native';
}

/**
 * The window buttons the app draws itself, in the top right corner. The
 * sidebar and the page header move the window, so no bar spans the top.
 */
export function WindowButtons({ frame }: { frame: WindowFrame }) {
  if (frame !== 'custom') return null;
  const appWindow = getCurrentWindow();
  const button =
    'grid h-full w-11.5 place-items-center text-ink transition-colors hover:bg-black/8 focus-visible:bg-black/8 focus-visible:outline-none';
  return (
    <div className="fixed top-0 right-0 z-40 flex h-(--titlebar)">
      <button
        type="button"
        aria-label="Minimize"
        className={button}
        onClick={() => void appWindow.minimize()}
      >
        <svg width="10" height="10" aria-hidden="true">
          <path d="M0 5.5h10" stroke="currentColor" />
        </svg>
      </button>
      <button
        type="button"
        aria-label="Maximize or restore"
        className={button}
        onClick={() => void appWindow.toggleMaximize()}
      >
        <svg width="10" height="10" aria-hidden="true">
          <rect x="0.5" y="0.5" width="9" height="9" fill="none" stroke="currentColor" />
        </svg>
      </button>
      <button
        type="button"
        aria-label="Close"
        className={`${button} hover:bg-[#c42b1c] hover:text-white focus-visible:bg-[#c42b1c] focus-visible:text-white`}
        onClick={() => void appWindow.close()}
      >
        <svg width="10" height="10" aria-hidden="true">
          <path d="M0 0l10 10M10 0L0 10" stroke="currentColor" />
        </svg>
      </button>
    </div>
  );
}
