import { Slot } from "@radix-ui/react-slot"
import { cva, type VariantProps } from "class-variance-authority"
import type { ButtonHTMLAttributes } from "react"
import type { LucideIcon } from "lucide-react"

import { cn } from "./cn"

const buttonVariants = cva(
  "inline-flex items-center justify-center gap-2 whitespace-nowrap rounded-md text-sm font-medium transition-colors shrink-0 min-h-6 min-w-6 disabled:cursor-not-allowed disabled:opacity-50 disabled:[&>*]:pointer-events-none",
  {
    variants: {
      variant: {
        default: "bg-amber text-abyss hover:bg-amber/90",
        outline: "border border-line bg-panel text-ink hover:bg-wash",
        ghost: "text-ink hover:bg-wash",
      },
      size: {
        default: "h-9 px-4",
        sm: "h-8 px-3 text-xs",
      },
    },
    defaultVariants: { variant: "default", size: "default" },
  },
)

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> &
  VariantProps<typeof buttonVariants> & { asChild?: boolean }

export function Button({ className, variant, size, asChild = false, ...props }: ButtonProps) {
  const Comp = asChild ? Slot : "button"
  return <Comp {...(asChild ? {} : { type: "button" as const })} className={cn(buttonVariants({ variant, size }), className)} {...props} />
}

type IconButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  icon: LucideIcon
  label: string
}

/** A 32 px square ghost button. Focus uses the shared amber outline. */
export function IconButton({ icon: Icon, label, className, ...props }: IconButtonProps) {
  return (
    <Button variant="ghost" size="sm" className={cn("size-8 px-0", className)} aria-label={label} {...props}>
      <Icon className="size-4" aria-hidden />
    </Button>
  )
}

export { buttonVariants }
