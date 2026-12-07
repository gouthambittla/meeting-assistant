const dateFormat = new Intl.DateTimeFormat("en-GB", {
  weekday: "short",
  day: "numeric",
  month: "short",
});

/** "Mon, 7 Dec" */
function formatToday(d: Date): string {
  const parts = Object.fromEntries(
    dateFormat.formatToParts(d).map((p) => [p.type, p.value]),
  );
  return `${parts.weekday}, ${parts.day} ${parts.month}`;
}

export function TopBar({ onOpenCommandBar }: { onOpenCommandBar(): void }) {
  return (
    <header className="topbar">
      <button type="button" className="search" onClick={onOpenCommandBar}>
        <span>Search meetings or type a command</span>
        <kbd>Ctrl K</kbd>
      </button>
      <time className="topbar-date" data-testid="topbar-date">
        {formatToday(new Date())}
      </time>
    </header>
  );
}
