/**
 * A command someone will type, word by word. Each word is an inline block, so a word that fits on
 * a line, such as `--runtime`, never breaks at its hyphens, while a word wider than the line, such
 * as a 32-character ID, still wraps inside its block. Selecting or copying it gives the original
 * text.
 */
export function CommandWords({ command }: { command: string }) {
  return (
    <>
      {command.split(/(\s+)/).map((word, index) =>
        /^\s+$/.test(word) || !word ? (
          word
        ) : (
          <span key={index} className="inline-block max-w-full [overflow-wrap:anywhere]">
            {word}
          </span>
        ),
      )}
    </>
  );
}
