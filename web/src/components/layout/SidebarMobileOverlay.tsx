import { useScrimEntry } from "../ui/useScrimEntry";

export function SidebarMobileOverlay({ open, onClose }: { open: boolean; onClose: () => void }) {
  const scrimRef = useScrimEntry<HTMLDivElement>(open);
  if (!open) return null;
  return (
    <div
      ref={scrimRef}
      className="fixed inset-0 z-40 glass-overlay md:hidden"
      onClick={onClose}
      aria-hidden="true"
    />
  );
}
