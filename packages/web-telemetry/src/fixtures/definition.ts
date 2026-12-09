/**
 * An invented site's definition, for the tests: a recipe site with one essential category and
 * three optional ones. Not shipped; every site writes its own.
 */
import type { Definition } from "../definition";

export function fixtureDefinition(): Definition {
  return {
    listVersion: "3",
    attributes: [
      "app.build",
      "page.route",
      "page.kind",
      "http.request.method",
      "http.route",
      "http.response.status_code",
      "request.outcome",
      "exception.type",
      "exception.message",
      "exception.stacktrace",
      "error.count",
      "vital.name",
      "vital.value",
      "vital.rating",
      "load.ttfb_ms",
      "load.dom_interactive_ms",
      "load.complete_ms",
      "control.name",
      "control.role",
      "url.full",
      "visitor.id",
      "visitor.visits",
      "page.visible_ms",
      "page.scroll_pct",
      "search.query",
      "search.filters",
      "device.screen",
      "device.browser",
      "device.os",
    ],
    categories: [
      { id: "essential", name: "Keeping the site working", summary: "Pages, errors and speed.", essential: true },
      { id: "returning", name: "Knowing you came back", summary: "A random id kept on this device.", essential: false },
      { id: "usage", name: "How recipes are found", summary: "Searches and time on a page.", essential: false },
      { id: "device", name: "Your device", summary: "Screen size and browser.", essential: false },
    ],
    dataPoints: [
      { event: "page.view", category: "essential", attributes: ["page.route", "page.kind", "app.build", "url.full"] },
      {
        event: "http.request",
        category: "essential",
        attributes: ["http.request.method", "http.route", "http.response.status_code", "request.outcome"],
      },
      {
        event: "error",
        category: "essential",
        attributes: ["exception.type", "exception.message", "exception.stacktrace", "error.count"],
      },
      { event: "web.vital", category: "essential", attributes: ["vital.name", "vital.value", "vital.rating"] },
      {
        event: "page.load",
        category: "essential",
        attributes: ["load.ttfb_ms", "load.dom_interactive_ms", "load.complete_ms"],
      },
      { event: "ui.click", category: "essential", attributes: ["control.name", "control.role"] },
      { event: "visitor.return", category: "returning", attributes: ["visitor.id", "visitor.visits"] },
      { event: "page.leave", category: "usage", attributes: ["page.visible_ms", "page.scroll_pct"] },
      { event: "search.run", category: "usage", attributes: ["search.query", "search.filters"] },
      { event: "device.info", category: "device", attributes: ["device.screen", "device.browser", "device.os"] },
    ],
  };
}
