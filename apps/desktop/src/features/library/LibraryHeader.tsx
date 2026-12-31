import type { ReactNode } from "react";
import { NavLink } from "react-router";
import { LIBRARY_VIEWS } from "./views";
import "./library-header.css";

interface LibraryHeaderProps {
  title: string;
  /** Count line under the title. */
  children?: ReactNode;
  action?: ReactNode;
}

/**
 * Header shared by the Library views, which are tabs above the title.
 */
export function LibraryHeader({ title, children, action }: LibraryHeaderProps) {
  return (
    <>
      <nav className="sm-library-tabs" aria-label="Library views">
        {LIBRARY_VIEWS.map((v) => (
          <NavLink key={v.to} className="sm-library-tab" to={v.to}>
            {v.label}
          </NavLink>
        ))}
      </nav>
      <header className="sm-page-head">
        <div className="sm-page-header">
          <h1 className="sm-page-title">{title}</h1>
          {children}
        </div>
        {action}
      </header>
    </>
  );
}
