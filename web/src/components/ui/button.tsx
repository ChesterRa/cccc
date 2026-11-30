import * as React from "react";
import { Slot } from "@radix-ui/react-slot";
import { type VariantProps } from "class-variance-authority";

import { cn } from "@/lib/utils";
import { buttonVariants } from "@/components/ui/button-variants";

export interface ButtonProps
  extends React.ButtonHTMLAttributes<HTMLButtonElement>, VariantProps<typeof buttonVariants> {
  asChild?: boolean;
}

/**
 * The press rule in index.css sinks a key's child elements, so its text has to sit in an
 * element too. Adjacent text runs share one span, as they shared one anonymous flex item,
 * and whitespace-only runs stay bare so they add no flex item and no gap. Every render takes
 * the same path, so a child keeps its key (and its state) when a label appears or goes.
 */
function wrapTextRuns(children: React.ReactNode): React.ReactNode[] {
  const nodes = React.Children.toArray(children);
  const out: React.ReactNode[] = [];
  let run = "";
  const flush = () => {
    if (run.trim()) out.push(<span key={`text-run-${out.length}`}>{run}</span>);
    else if (run) out.push(run);
    run = "";
  };
  for (const node of nodes) {
    if (typeof node === "string" || typeof node === "number") {
      run += String(node);
    } else {
      flush();
      out.push(node);
    }
  }
  flush();
  return out;
}

const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant, size, asChild = false, children, ...props }, ref) => {
    const classes = cn(buttonVariants({ variant, size, className }));
    if (asChild) {
      return (
        <Slot className={classes} ref={ref} {...props}>
          {children}
        </Slot>
      );
    }
    return (
      <button className={classes} ref={ref} {...props}>
        {wrapTextRuns(children)}
      </button>
    );
  },
);
Button.displayName = "Button";

export { Button };
