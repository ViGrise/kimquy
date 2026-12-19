// Which page the address names. Links are ordinary anchors, so a person can
// also open one in another tab or copy it.

import { useSyncExternalStore } from 'react';

const listeners = new Set<() => void>();

const tell = () => {
  for (const listener of listeners) listener();
};

/** Shows the page at `path` without loading the document again. */
export function navigate(path: string) {
  window.history.pushState(null, '', path);
  tell();
}

/** Leaves a click to the browser when it would not open in this tab. */
function follow(event: MouseEvent) {
  if (event.defaultPrevented || event.button !== 0) return;
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  const link = event.target instanceof Element ? event.target.closest('a') : null;
  if (!link || link.target || link.hasAttribute('download')) return;
  if (link.origin !== window.location.origin) return;
  event.preventDefault();
  if (link.pathname !== window.location.pathname) navigate(link.pathname);
}

function subscribe(listener: () => void) {
  if (listeners.size === 0) {
    window.addEventListener('popstate', tell);
    document.addEventListener('click', follow);
  }
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) {
      window.removeEventListener('popstate', tell);
      document.removeEventListener('click', follow);
    }
  };
}

/** The parts of the path, such as `['catalog', '<id>']`. */
export function useRoute(): string[] {
  const path = useSyncExternalStore(subscribe, () => window.location.pathname);
  return path.split('/').filter(Boolean);
}
