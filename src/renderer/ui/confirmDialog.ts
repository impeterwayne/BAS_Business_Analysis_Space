export interface ConfirmDialogOptions {
  title?: string;
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
}

/**
 * In-app confirmation modal layered above the primary #modal-overlay.
 * Replaces synchronous window.confirm(), which is silently suppressed on macOS WKWebView
 * and triggers unstyled blocking GTK dialogs on Linux WebKitGTK.
 */
export function showConfirmDialog(options: ConfirmDialogOptions | string): Promise<boolean> {
  const opts: ConfirmDialogOptions = typeof options === 'string' ? { message: options } : options;
  const {
    title = 'Confirm',
    message,
    confirmLabel = 'Confirm',
    cancelLabel = 'Cancel',
    danger = false,
  } = opts;

  return new Promise<boolean>((resolve) => {
    const overlay = document.createElement('div');
    overlay.className = 'modal-overlay confirm-dialog-overlay';
    overlay.setAttribute('role', 'dialog');
    overlay.setAttribute('aria-modal', 'true');

    const modal = document.createElement('div');
    modal.className = 'modal confirm-dialog-modal';

    const header = document.createElement('div');
    header.className = 'modal-header';

    const heading = document.createElement('h3');
    heading.textContent = title;

    const closeBtn = document.createElement('button');
    closeBtn.type = 'button';
    closeBtn.className = 'btn-icon';
    closeBtn.setAttribute('aria-label', 'Close');
    closeBtn.innerHTML = '<img src="icons/close.svg" width="16" height="16" alt="" />';

    header.appendChild(heading);
    header.appendChild(closeBtn);

    const body = document.createElement('div');
    body.className = 'modal-body';

    const text = document.createElement('p');
    text.className = 'confirm-dialog-message';
    text.textContent = message;
    body.appendChild(text);

    const footer = document.createElement('div');
    footer.className = 'modal-footer';

    const cancelBtn = document.createElement('button');
    cancelBtn.type = 'button';
    cancelBtn.className = 'btn-secondary';
    cancelBtn.textContent = cancelLabel;

    const confirmBtn = document.createElement('button');
    confirmBtn.type = 'button';
    confirmBtn.className = danger ? 'btn-primary danger-btn' : 'btn-primary';
    confirmBtn.textContent = confirmLabel;

    footer.appendChild(cancelBtn);
    footer.appendChild(confirmBtn);

    modal.appendChild(header);
    modal.appendChild(body);
    modal.appendChild(footer);
    overlay.appendChild(modal);

    const previouslyFocused = document.activeElement as HTMLElement | null;
    let settled = false;
    let openRafId: number | null = null;

    const cleanup = (result: boolean) => {
      if (settled) return;
      settled = true;
      if (openRafId !== null) {
        cancelAnimationFrame(openRafId);
        openRafId = null;
      }
      document.removeEventListener('keydown', onKeyDown, true);
      overlay.remove();
      if (previouslyFocused && typeof previouslyFocused.focus === 'function' && previouslyFocused.isConnected) {
        previouslyFocused.focus();
      }
      resolve(result);
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        cleanup(false);
      }
    };

    closeBtn.addEventListener('click', () => cleanup(false));
    cancelBtn.addEventListener('click', () => cleanup(false));
    confirmBtn.addEventListener('click', () => cleanup(true));
    overlay.addEventListener('click', (e) => {
      if (e.target === overlay) cleanup(false);
    });

    document.addEventListener('keydown', onKeyDown, true);
    document.body.appendChild(overlay);
    void overlay.offsetWidth;
    openRafId = requestAnimationFrame(() => {
      openRafId = null;
      overlay.classList.add('is-open');
    });
    (danger ? cancelBtn : confirmBtn).focus({ preventScroll: true });
  });
}
