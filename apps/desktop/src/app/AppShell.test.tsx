import { render, screen, within } from "@testing-library/react";
import { createMemoryRouter, RouterProvider } from "react-router";
import { routes } from "./App";

function renderAt(path: string) {
  const router = createMemoryRouter(routes, { initialEntries: [path] });
  render(<RouterProvider router={router} />);
}

describe("AppShell", () => {
  it("redirects the root route to Overview", async () => {
    renderAt("/");
    expect(await screen.findByRole("heading", { level: 1, name: "Overview" })).toBeInTheDocument();
  });

  it("shows only implemented primary destinations", async () => {
    renderAt("/overview");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    const labels = Array.from(nav.querySelectorAll("a")).map((a) => a.textContent);
    expect(labels).toEqual(["Overview", "Library", "Atlas", "Compare", "Settings"]);
  });

  it("marks only the open library view as current", async () => {
    renderAt("/library/albums");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    const library = within(nav).getByRole("link", { name: "Library" });
    expect(library).not.toHaveAttribute("aria-current");
    expect(within(nav).getByRole("link", { name: "Albums" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    expect(nav.querySelectorAll('[aria-current="page"]')).toHaveLength(1);
  });

  it("renders an honest empty player with no dead controls", async () => {
    renderAt("/atlas");
    expect(await screen.findByText("Nothing playing")).toBeInTheDocument();
    const player = screen.getByRole("contentinfo", { name: "Playback" });
    expect(player.querySelectorAll("button, input")).toHaveLength(0);
  });

  it("redirects unknown library views to tracks", async () => {
    renderAt("/library/nonsense");
    expect(await screen.findByRole("heading", { level: 1, name: "Tracks" })).toBeInTheDocument();
  });

  it("offers every library view as a tab, for the rail that hides them", async () => {
    renderAt("/library/collections");
    const tabs = await screen.findByRole("navigation", { name: "Library views" });
    const labels = within(tabs)
      .getAllByRole("link")
      .map((a) => a.textContent);
    expect(labels).toEqual(["Tracks", "Albums", "Artists", "Collections"]);
    expect(within(tabs).getByRole("link", { name: "Collections" })).toHaveAttribute(
      "aria-current",
      "page",
    );
  });

  it("names the view in the title and links back up the breadcrumb", async () => {
    renderAt("/library/albums");
    const crumbs = await screen.findByRole("navigation", { name: "Breadcrumb" });
    expect(document.title).toBe("Albums · SonicMirror");
    expect(within(crumbs).getByRole("link", { name: "Library" })).toHaveAttribute(
      "href",
      "/library",
    );
  });

  it("shows the current location as a breadcrumb", async () => {
    renderAt("/library/albums");
    const crumbs = await screen.findByRole("navigation", { name: "Breadcrumb" });
    expect(crumbs).toHaveTextContent("Library/Albums");
  });

  it("omits the track count when the catalog is unavailable", async () => {
    renderAt("/overview");
    expect(await screen.findByText("LOCAL · this device")).toBeInTheDocument();
    expect(screen.queryByText(/\d+ tracks?$/)).not.toBeInTheDocument();
  });
});
