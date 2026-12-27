# Server Variant Keys

`server` is an opaque deployment-variant key supplied by an external project
definition, not a UI display suffix or Runtime enum. For example, a resource
catalog may provide `engine-a.region-1` without requiring a Runtime code change.

## Rules

- New keys should be lowercase ASCII.
- Prefer `<upstream>.<variant>` unless a future backend needs a more specific namespace.
- Do not persist display-only suffixes as server keys.
- Do not add narrow database `CHECK` constraints for server keys. Use `server_variants` as the catalog.
- Keep user-facing display labels separate from persisted server keys.
- Keep all project-specific keys in external resource data rather than Runtime defaults.
- In a package's `control.json`, `server` is the server the package was made on
  ([package-reference.md](package-reference.md), "Self-contained source layout").
- A distribution channel has no member of its own: one whose application id differs is a key of its
  own (`<upstream>.<variant>`), since a key names one application id per device system.
