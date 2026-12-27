import React, {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown, Droplet, Info, Loader2, X } from "lucide-react";
import { statusKind, statusLabel } from "./logic";

export function Logo({ size = 36 }: { size?: number }) {
  return (
    <span
      className="logo-mark"
      style={{
        width: size,
        height: size,
        borderRadius: Math.round(size * 0.31),
      }}
    >
      <svg
        viewBox="0 0 24 24"
        width={Math.round(size * 0.6)}
        height={Math.round(size * 0.6)}
        aria-hidden="true"
      >
        <path
          d="M12 2.6c3.4 4.1 6.4 7.6 6.4 11.3a6.4 6.4 0 1 1-12.8 0C5.6 10.2 8.6 6.7 12 2.6Z"
          fill="currentColor"
          opacity="0.95"
        />
        <path
          d="M8.3 14.4c.5 1.6 1.8 2.6 3.4 2.8"
          stroke="#0f66d0"
          strokeWidth="1.5"
          strokeLinecap="round"
          fill="none"
          opacity="0.7"
        />
      </svg>
    </span>
  );
}

export function WaitDots() {
  return (
    <span className="wait-dots" aria-hidden="true">
      <span>.</span>
      <span>.</span>
      <span>.</span>
    </span>
  );
}

export function SpinIcon({ size = 16 }: { size?: number }) {
  return <Loader2 size={size} className="spin" aria-hidden="true" />;
}

export function StatusBadge({
  status,
  small,
}: {
  status?: string;
  small?: boolean;
}) {
  return (
    <span
      className={`badge ${statusKind(status)}`}
      style={small ? { height: 19, fontSize: 11, padding: "0 6px" } : undefined}
    >
      {statusLabel(status)}
    </span>
  );
}

export interface SelectOption {
  value: string;
  label: string;
}

interface SelectProps {
  value: string;
  options: SelectOption[];
  onChange: (v: string) => void;
  placeholder?: string;
  variant?: "input" | "filter" | "sm";
  active?: boolean;
  disabled?: boolean;
  ariaLabel?: string;
}

export function Select({
  value,
  options,
  onChange,
  placeholder = "—",
  variant = "input",
  active,
  disabled,
  ariaLabel,
}: SelectProps) {
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState<{
    left: number;
    top: number;
    width: number;
    maxHeight: number;
  } | null>(null);
  const btnRef = useRef<HTMLButtonElement | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const current = options.find((o) => String(o.value) === String(value));

  const position = useCallback(() => {
    const el = btnRef.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const width = Math.max(r.width, 160);
    const maxH = Math.min(300, Math.round(window.innerHeight * 0.5));
    const below = window.innerHeight - r.bottom - 8;
    const above = r.top - 8;
    let top: number;
    if (below >= Math.min(maxH, 160) || below >= above) {
      top = r.bottom + 4;
    } else {
      top = Math.max(8, r.top - Math.min(maxH, above) - 4);
    }
    const left = Math.max(8, Math.min(r.left, window.innerWidth - width - 8));
    setPos({ left, top, width, maxHeight: maxH });
  }, []);

  useEffect(() => {
    if (!open) return;
    position();
    const onDown = (e: PointerEvent) => {
      const t = e.target as Node;
      if (btnRef.current?.contains(t) || menuRef.current?.contains(t)) return;
      setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    const onScroll = (e: Event) => {
      if (
        menuRef.current &&
        e.target instanceof Node &&
        menuRef.current.contains(e.target)
      )
        return;
      setOpen(false);
    };
    const onResize = () => position();
    document.addEventListener("pointerdown", onDown, true);
    document.addEventListener("keydown", onKey);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onResize);
    return () => {
      document.removeEventListener("pointerdown", onDown, true);
      document.removeEventListener("keydown", onKey);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onResize);
    };
  }, [open, position]);

  const cls = [
    "mselect-btn",
    variant === "filter" ? "filter" : "",
    variant === "sm" ? "sm" : "",
    open ? "open" : "",
    active || (variant === "filter" && value) ? "on" : "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <div className="mselect">
      <button
        ref={btnRef}
        type="button"
        className={cls}
        disabled={disabled}
        onClick={() => setOpen((v) => !v)}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={ariaLabel}
      >
        <span className={`val ${current ? "" : "placeholder"}`}>
          {current ? current.label : placeholder}
        </span>
        <ChevronDown size={15} />
      </button>
      {open &&
        pos &&
        createPortal(
          <div
            ref={menuRef}
            className="mselect-menu"
            role="listbox"
            style={{
              left: pos.left,
              top: pos.top,
              width: pos.width,
              maxHeight: pos.maxHeight,
            }}
          >
            {options.map((opt) => {
              const on = String(opt.value) === String(value);
              return (
                <button
                  key={opt.value}
                  type="button"
                  role="option"
                  aria-selected={on}
                  className={`mselect-opt ${on ? "on" : ""}`}
                  onClick={() => {
                    setOpen(false);
                    if (String(opt.value) !== String(value))
                      onChange(String(opt.value));
                  }}
                >
                  <span className="grow">{opt.label}</span>
                  {on && <Check size={14} />}
                </button>
              );
            })}
          </div>,
          document.body,
        )}
    </div>
  );
}

interface ModalProps {
  title?: React.ReactNode;
  sub?: React.ReactNode;
  onClose: () => void;
  children: React.ReactNode;
  footer?: React.ReactNode;
  size?: "sm" | "md" | "lg";
  icon?: React.ReactNode;
}

export function Modal({
  title,
  sub,
  onClose,
  children,
  footer,
  size = "md",
  icon,
}: ModalProps) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [onClose]);
  return (
    <div
      className="overlay"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        className={`modal ${size === "sm" ? "sm" : size === "lg" ? "lg" : ""}`}
        role="dialog"
        aria-modal="true"
      >
        {(title || sub) && (
          <div className="modal-head">
            {icon && <span className="stat-icon">{icon}</span>}
            <div className="grow">
              {title && <h2>{title}</h2>}
              {sub && <div className="sub">{sub}</div>}
            </div>
            <button className="iconbtn" onClick={onClose} aria-label="Закрыть">
              <X size={18} />
            </button>
          </div>
        )}
        <div className="modal-body">{children}</div>
        {footer && <div className="modal-foot">{footer}</div>}
      </div>
    </div>
  );
}

export function Empty({
  icon,
  title,
  text,
  children,
}: {
  icon?: React.ReactNode;
  title: string;
  text?: string;
  children?: React.ReactNode;
}) {
  return (
    <div className="empty">
      {icon && <div className="empty-icon">{icon}</div>}
      <div className="empty-title">{title}</div>
      {text && <div className="empty-text">{text}</div>}
      {children}
    </div>
  );
}

export function Alert({
  kind,
  children,
}: {
  kind?: "info" | "warn" | "danger" | "ok";
  children: React.ReactNode;
}) {
  return (
    <div
      className={`alert ${kind === "info" ? "" : kind === "warn" ? "warn" : kind === "danger" ? "danger" : "ok"}`}
    >
      <Info size={16} style={{ flex: "none", marginTop: 1 }} />
      <div className="grow">{children}</div>
    </div>
  );
}

export interface MenuItem {
  label?: React.ReactNode;
  onClick?: () => void;
  danger?: boolean;
  disabled?: boolean;
  icon?: React.ReactNode;
  hint?: string;
  separator?: boolean;
  heading?: string;
}

export function PopupMenu({
  x,
  y,
  items,
  onClose,
}: {
  x: number;
  y: number;
  items: MenuItem[];
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement | null>(null);
  const [pos, setPos] = useState({ left: x, top: y });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    const left = Math.max(8, Math.min(x, window.innerWidth - w - 8));
    const top = Math.max(8, Math.min(y, window.innerHeight - h - 8));
    setPos({ left, top });
  }, [x, y]);
  useEffect(() => {
    const onDown = (e: PointerEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey);
    window.addEventListener("resize", onClose);
    window.addEventListener("blur", onClose);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("resize", onClose);
      window.removeEventListener("blur", onClose);
    };
  }, [onClose]);
  return createPortal(
    <div
      ref={ref}
      className="menu"
      style={{ left: pos.left, top: pos.top }}
      role="menu"
    >
      {items.map((it, i) => {
        if (it.separator) return <div key={i} className="menu-sep" />;
        if (it.heading)
          return (
            <div key={i} className="menu-label">
              {it.heading}
            </div>
          );
        return (
          <button
            key={i}
            type="button"
            className={`menu-item ${it.danger ? "danger" : ""}`}
            disabled={it.disabled}
            onClick={() => {
              onClose();
              it.onClick?.();
            }}
          >
            {it.icon}
            <span className="grow">{it.label}</span>
            {it.hint && <span className="muted">{it.hint}</span>}
          </button>
        );
      })}
    </div>,
    document.body,
  );
}

export function ToastHost({ text }: { text: string }) {
  if (!text) return null;
  return (
    <div className="toast" role="status">
      {text}
    </div>
  );
}

export function ConfirmHost({
  req,
  onResolve,
}: {
  req: {
    title: string;
    text?: string;
    okLabel?: string;
    cancelLabel?: string;
    danger?: boolean;
  } | null;
  onResolve: (ok: boolean) => void;
}) {
  if (!req) return null;
  return (
    <Modal
      title={req.title}
      sub={req.text}
      size="sm"
      onClose={() => onResolve(false)}
      footer={
        <>
          <button className="btn outline" onClick={() => onResolve(false)}>
            {req.cancelLabel || "Отмена"}
          </button>
          <button
            className={`btn ${req.danger ? "danger-solid" : "primary"}`}
            onClick={() => onResolve(true)}
            autoFocus
          >
            {req.okLabel || "Подтвердить"}
          </button>
        </>
      }
    >
      <div />
    </Modal>
  );
}

export function Field({
  label,
  hint,
  children,
  className,
}: {
  label?: React.ReactNode;
  hint?: React.ReactNode;
  children: React.ReactNode;
  className?: string;
}) {
  return (
    <div className={`field ${className || ""}`}>
      {label && <label>{label}</label>}
      {children}
      {hint && <div className="hint">{hint}</div>}
    </div>
  );
}

export function ThemeButton({
  mode,
  isDark,
  onToggle,
}: {
  mode: string;
  isDark: boolean;
  onToggle: () => void;
}) {
  const label =
    mode === "system"
      ? "Как в системе"
      : isDark
        ? "Тёмная тема"
        : "Светлая тема";
  return (
    <button
      type="button"
      className="auth-theme"
      onClick={onToggle}
      title="Переключить тему"
    >
      <Droplet size={14} />
      {label}
    </button>
  );
}

export function CardTitle({
  children,
  right,
}: {
  children: React.ReactNode;
  right?: React.ReactNode;
}) {
  return (
    <div className="panel-head">
      <div className="panel-title grow">{children}</div>
      {right}
    </div>
  );
}

export function ConfirmText() {
  return null;
}
