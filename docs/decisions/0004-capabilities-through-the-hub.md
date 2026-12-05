# 0004. A provider's capability reaches clients only through hub products and the brokerage interface.

Accepted 2026-11-19.

## Context

A vendor offers its own tools, endpoints and payloads. A route named for a vendor, such as `read/venue/<handle>/<tool>`, puts that vendor's shape on the wire: a client written against it works with that vendor alone, and no second provider can serve the same read.

## Decision

A provider's capability is served only as a platform product or interface: a `DataProduct` row of the hub or an answer of a seam trait (`ExecutionOps`), in fields a second provider could fill. No route, core row or product word names a vendor; a vendor appears to a client only as an identity, such as a `provider=` pin. A compiled-in provider declares no verb, node, field or product of its own. A capability that fits no product or interface is a line in its plugin's page, never a route.

## Alternatives

- A venue-named route per capability: every client learns each vendor's shape, and the agent's reads stop working when the user changes provider.
- Pass the vendor's payload through a generic route: the same coupling, without a type the kernel checks.

## Consequences

- A new provider fills products that exist; no client changes.
- A capability waits until a product or interface holds it.
- [The provider blueprint](../plugins/provider.md) checks it: "No surface of its own".

## Held by

`no_route_names_a_vendor` in `engine/crates/taji/src/wire/routes.rs`; `a_provider_declares_no_surface_of_its_own` in `engine/crates/taji-plugin/tests/schema.rs`; `the_seam_names_no_read_by_string` in `engine/crates/taji-plugin/tests/boundaries.rs`.
