"use client";

import { useRef, useState } from "react";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import type { RewardItem } from "@/lib/types";

interface RedeemDialogProps {
  reward: RewardItem | null;
  onOpenChange: (open: boolean) => void;
  onConfirmRedeem: (reward: RewardItem, idempotencyKey: string) => Promise<void>;
}

export function RedeemDialog({
  reward,
  onOpenChange,
  onConfirmRedeem,
}: RedeemDialogProps) {
  return (
    <AlertDialog
      open={reward !== null}
      onOpenChange={(nextOpen) => {
        if (!nextOpen) {
          onOpenChange(false);
        }
      }}
    >
      {reward && (
        <RedeemDialogBody
          key={reward.id}
          reward={reward}
          onClose={() => onOpenChange(false)}
          onConfirmRedeem={onConfirmRedeem}
        />
      )}
    </AlertDialog>
  );
}

function RedeemDialogBody({
  reward,
  onClose,
  onConfirmRedeem,
}: {
  reward: RewardItem;
  onClose: () => void;
  onConfirmRedeem: (reward: RewardItem, idempotencyKey: string) => Promise<void>;
}) {
  const idempotencyKeyRef = useRef<string | null>(null);
  const inFlightRef = useRef(false);
  const [submitting, setSubmitting] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  async function handleConfirm() {
    if (inFlightRef.current) return;
    if (!idempotencyKeyRef.current) {
      idempotencyKeyRef.current = crypto.randomUUID();
    }
    inFlightRef.current = true;
    setSubmitting(true);
    setErrorMessage(null);
    try {
      await onConfirmRedeem(reward, idempotencyKeyRef.current);
      onClose();
    } catch (err) {
      setErrorMessage(
        err instanceof Error ? err.message : "Could not redeem reward. Try again."
      );
    } finally {
      inFlightRef.current = false;
      setSubmitting(false);
    }
  }

  return (
    <AlertDialogContent data-testid="redeem-confirm-dialog">
      <AlertDialogHeader>
        <AlertDialogTitle>
          Spend {reward.price} coins on {reward.name}?
        </AlertDialogTitle>
        <AlertDialogDescription>
          Coins are deducted right away and this redemption is saved to your history.
        </AlertDialogDescription>
      </AlertDialogHeader>

      {errorMessage && (
        <div
          role="alert"
          data-testid="redeem-dialog-error"
          className="rounded-xl border border-red-500/40 bg-red-500/10 px-3 py-2 text-xs text-red-200"
        >
          {errorMessage}
        </div>
      )}

      <AlertDialogFooter>
        <AlertDialogCancel
          autoFocus
          disabled={submitting}
          data-testid="redeem-confirm-cancel"
          className="min-h-[44px]"
        >
          Cancel
        </AlertDialogCancel>
        <Button
          type="button"
          disabled={submitting}
          onClick={() => void handleConfirm()}
          data-testid="redeem-confirm-submit"
          className="min-h-[44px] bg-emerald-500 text-zinc-950 hover:bg-emerald-400 font-semibold focus-visible:ring-2 focus-visible:ring-emerald-300"
        >
          {submitting
            ? "Redeeming..."
            : errorMessage
              ? "Retry redeem"
              : "Redeem"}
        </Button>
      </AlertDialogFooter>
    </AlertDialogContent>
  );
}
