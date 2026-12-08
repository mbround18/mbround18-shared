# schema.org fixtures

These pages are **synthesized**, not recorded: no venue website was fetched to
make them. Their shapes copy what common CMS and events plugins emit
(a single event per block, an `@graph` with the site and page alongside the
events, an `ItemList` of `ListItem`s, a top-level array, a broken block, times
with and without offsets, `@type` as a list or a full URL).

Each `*.html` has a `*.golden.json` next to it: what
`mbr_event_feeds::schemaorg::extract` returns, serialized. Regenerate after a
deliberate change with

    UPDATE_GOLDEN=1 cargo test -p mbr-event-feeds --test schemaorg

and read the diff before keeping it.
