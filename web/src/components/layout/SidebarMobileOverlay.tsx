export function SidebarMobileOverlay({ open, onClose }: { open: boolean; onClose: () => void }) {
  if (!open) return null;
  return (
    <div
      className="fixed inset-0 z-40 glass-overlay animate-fade-in md:hidden"
      onClick={onClose}
      aria-hidden="true"
    />
  );
}
