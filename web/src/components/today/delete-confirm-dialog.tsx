"use client";

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";

export type DeleteTargetKind = "goal" | "action" | "to-do" | "reward";

interface DeleteConfirmDialogProps {
  open: boolean;
  kind: DeleteTargetKind;
  itemTitle?: string;
  onOpenChange: (open: boolean) => void;
  onConfirm: () => void | Promise<void>;
}

export function DeleteConfirmDialog({
  open,
  kind,
  itemTitle,
  onOpenChange,
  onConfirm,
}: DeleteConfirmDialogProps) {
  const description =
    kind === "reward"
      ? "It leaves your list. Your past redemptions stay in your history."
      : `${itemTitle ? `"${itemTitle}" leaves your list. ` : "It leaves your list. "}Your past progress stays in your history.`;

  return (
    <AlertDialog open={open} onOpenChange={onOpenChange}>
      <AlertDialogContent data-testid="delete-confirm-dialog">
        <AlertDialogHeader>
          <AlertDialogTitle>
            Delete this {kind}?
          </AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel autoFocus data-testid="delete-confirm-cancel">
            Cancel
          </AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            onClick={() => void onConfirm()}
            data-testid="delete-confirm-submit"
          >
            Delete
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
