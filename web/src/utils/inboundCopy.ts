export function isInboundCopy(event: { by?: unknown; data?: unknown }): boolean {
  if (typeof event.by === "string" && event.by.startsWith("group_bridge:")) return true;
  if (!event.data || typeof event.data !== "object") return false;
  const { src_group_id, src_instance_id } = event.data as {
    src_group_id?: unknown;
    src_instance_id?: unknown;
  };
  return (
    (typeof src_group_id === "string" && src_group_id !== "") ||
    (typeof src_instance_id === "string" && src_instance_id !== "")
  );
}
