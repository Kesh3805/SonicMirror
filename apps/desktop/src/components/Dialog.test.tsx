import { fireEvent, render, screen } from "@testing-library/react";
import { Dialog } from "./Dialog";

describe("Dialog", () => {
  it("keeps Tab inside the panel in both directions", () => {
    render(
      <Dialog title="Rename" onClose={() => {}}>
        <input aria-label="Name" />
        <button type="button">Save</button>
        <button type="button" disabled>
          Later
        </button>
      </Dialog>,
    );
    const close = screen.getByRole("button", { name: "Close" });
    const save = screen.getByRole("button", { name: "Save" });
    expect(screen.getByLabelText("Name")).toHaveFocus();

    save.focus();
    fireEvent.keyDown(save, { key: "Tab" });
    expect(close).toHaveFocus();

    fireEvent.keyDown(close, { key: "Tab", shiftKey: true });
    expect(save).toHaveFocus();
  });

  it("returns focus to the control that opened it", () => {
    render(<button type="button">Open</button>);
    const opener = screen.getByRole("button", { name: "Open" });
    opener.focus();
    const view = render(
      <Dialog title="Rename" onClose={() => {}}>
        <input aria-label="Name" />
      </Dialog>,
    );
    view.unmount();
    expect(opener).toHaveFocus();
  });
});
