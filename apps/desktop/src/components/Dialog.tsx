import { X } from "lucide-react";
import { type KeyboardEvent, type ReactNode, useEffect, useId, useRef } from "react";
import { createPortal } from "react-dom";
import "./dialog.css";

interface DialogProps {
  title: string;
  onClose: () => void;
  children: ReactNode;
  /** Wider body for lists. */
  wide?: boolean;
}

const FOCUSABLE =
  'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), summary';

/** Tab and Shift+Tab wrap inside the panel, so focus never reaches the page behind. */
function keepFocusInside(e: KeyboardEvent, panel: HTMLElement | null) {
  const items = panel ? [...panel.querySelectorAll<HTMLElement>(FOCUSABLE)] : [];
  const first = items[0];
  const last = items.at(-1);
  if (!first || !last) return;
  const at = document.activeElement;
  if (e.shiftKey ? at === first || at === panel : at === last) {
    e.preventDefault();
    (e.shiftKey ? last : first).focus();
  }
}

/**
 * Modal dialog: a scrim, a labelled panel, Escape and the close button to
 * dismiss, and focus moved inside on open, kept there, and returned on close.
 * Rendered on the body so no page region can cover or clip it.
 */
export function Dialog({ title, onClose, children, wide }: DialogProps) {
  const titleId = useId();
  const panelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    const panel = panelRef.current;
    const first = panel?.querySelector<HTMLElement>(
      "input, select, textarea, button:not([data-dialog-close])",
    );
    (first ?? panel)?.focus();
    return () => previous?.focus?.();
  }, []);

  return createPortal(
    <div className="sm-dialog-scrim" onMouseDown={onClose}>
      <div
        ref={panelRef}
        className="sm-dialog"
        data-wide={wide ? "" : undefined}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.stopPropagation();
            onClose();
          } else if (e.key === "Tab") {
            keepFocusInside(e, panelRef.current);
          }
        }}
      >
        <div className="sm-dialog-head">
          <h2 id={titleId} className="sm-dialog-title">
            {title}
          </h2>
          <button
            type="button"
            className="sm-button sm-button-quiet"
            onClick={onClose}
            aria-label="Close"
            data-dialog-close=""
          >
            <X size={16} aria-hidden="true" />
          </button>
        </div>
        {children}
      </div>
    </div>,
    document.body,
  );
}
