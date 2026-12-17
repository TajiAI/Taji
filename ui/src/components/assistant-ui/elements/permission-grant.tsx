"use client";

// The registry's `elements-permission-grant`, cut by hand to what an "always" grants, one caption a line: the card's own
// options are the agent's, answered by the kit's tool approval, so the element's fixed Deny / This session / Always row
// does not apply.
import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

export function PermissionReach({
  reach,
  className,
  ...props
}: Omit<ComponentProps<"div">, "children"> & { reach: readonly string[] }) {
  return (
    <div
      data-slot="permission-grant"
      className={cn("tw:flex tw:min-w-0 tw:flex-col tw:gap-0.5", className)}
      {...props}
    >
      {reach.map((line) => (
        <p key={line} className="tw:text-muted-foreground tw:min-w-0 tw:text-xs tw:wrap-anywhere">
          {line}
        </p>
      ))}
    </div>
  );
}
