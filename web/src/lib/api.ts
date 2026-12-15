import {
  ActionItem,
  AddActionPayload,
  AuthResponse,
  CoinLedgerEntry,
  CompleteTodoResponse,
  CreateGoalPayload,
  CreateTodoPayload,
  GoalWithActions,
  ListTodosResponse,
  MessageResponse,
  RefreshResponse,
  TickItem,
  TickStatus,
  TodoItem,
  UndoTickResponse,
  UpdateActionPayload,
  UpdateGoalPayload,
  UpdateTodoPayload,
} from "./types";

export function normalizeApiBaseUrl(raw?: string): string {
  const cleaned = (raw || "http://localhost:8080/v1").trim().replace(/\/+$/, "");
  if (!cleaned) {
    return "http://localhost:8080/v1";
  }
  return cleaned.endsWith("/v1") ? cleaned : `${cleaned}/v1`;
}

const API_BASE_URL = normalizeApiBaseUrl(process.env.NEXT_PUBLIC_API_URL);

let currentAccessToken: string | null = null;
let refreshPromise: Promise<string | null> | null = null;
let unauthorizedHandler: (() => void) | null = null;

export class ApiError extends Error {
  constructor(
    message: string,
    public status?: number,
    public code?: string,
    public coins_needed?: number
  ) {
    super(message);
    this.name = "ApiError";
  }
}

export function setAccessToken(token: string | null) {
  currentAccessToken = token;
}

export function getAccessToken(): string | null {
  return currentAccessToken;
}

export function setUnauthorizedHandler(handler: (() => void) | null) {
  unauthorizedHandler = handler;
}

async function parseErrorResponse(
  res: Response
): Promise<{ message: string; code?: string; coins_needed?: number }> {
  let message = `HTTP error ${res.status}`;
  let code: string | undefined;
  let coins_needed: number | undefined;
  try {
    const errJson = await res.json();
    if (errJson?.error?.message) {
      message = errJson.error.message;
    }
    if (errJson?.error?.code) {
      code = errJson.error.code;
    }
    if (typeof errJson?.error?.coins_needed === "number") {
      coins_needed = errJson.error.coins_needed;
    }
  } catch {
    // ignore json parse error
  }
  return { message, code, coins_needed };
}

export async function refreshAccessToken(): Promise<string | null> {
  if (refreshPromise) {
    return refreshPromise;
  }

  refreshPromise = (async () => {
    try {
      const res = await fetch(`${API_BASE_URL}/auth/refresh`, {
        method: "POST",
        credentials: "include",
      });

      if (!res.ok) {
        currentAccessToken = null;
        const { message, code } = await parseErrorResponse(res);
        throw new ApiError(message, res.status, code);
      }

      const data: RefreshResponse = await res.json();
      currentAccessToken = data.access_token;
      return data.access_token;
    } catch (err) {
      currentAccessToken = null;
      throw err;
    } finally {
      refreshPromise = null;
    }
  })();

  return refreshPromise;
}

export async function apiClient<T>(
  endpoint: string,
  options: RequestInit = {}
): Promise<T> {
  const url = endpoint.startsWith("http") ? endpoint : `${API_BASE_URL}${endpoint}`;
  const headers = new Headers(options.headers || {});

  if (
    options.body !== undefined &&
    !headers.has("Content-Type") &&
    !(options.body instanceof FormData)
  ) {
    headers.set("Content-Type", "application/json");
  }

  if (currentAccessToken && !headers.has("Authorization")) {
    headers.set("Authorization", `Bearer ${currentAccessToken}`);
  }

  const fetchOptions: RequestInit = {
    ...options,
    headers,
    credentials: "include",
  };

  let response: Response;
  try {
    response = await fetch(url, fetchOptions);
  } catch {
    throw new Error("Unable to reach authentication server. Please check your connection.");
  }

  const isAuthEndpoint = endpoint.includes("/auth/");
  if (response.status === 401 && !isAuthEndpoint) {
    try {
      const newAccessToken = await refreshAccessToken();
      if (newAccessToken) {
        headers.set("Authorization", `Bearer ${newAccessToken}`);
        response = await fetch(url, {
          ...fetchOptions,
          headers,
        });
      }
    } catch {
      unauthorizedHandler?.();
    }
  }

  if (!response.ok) {
    const { message, code, coins_needed } = await parseErrorResponse(response);
    if (response.status === 401 && !isAuthEndpoint) {
      unauthorizedHandler?.();
    }
    throw new ApiError(message, response.status, code, coins_needed);
  }

  if (
    response.status === 204 ||
    response.status === 205 ||
    response.headers.get("content-length") === "0"
  ) {
    return undefined as T;
  }

  const text = await response.text();
  if (!text.trim()) {
    return undefined as T;
  }

  return JSON.parse(text) as T;
}

export function registerAccount(payload: {
  email: string;
  password: string;
  full_name?: string;
}): Promise<MessageResponse> {
  return apiClient<MessageResponse>("/auth/register", {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function loginWithEmailApi(payload: {
  email: string;
  password: string;
}): Promise<AuthResponse> {
  return apiClient<AuthResponse>("/auth/login", {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function verifyEmailApi(payload: {
  token: string;
  password: string;
}): Promise<AuthResponse> {
  return apiClient<AuthResponse>("/auth/verify-email", {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function resendVerificationApi(email: string): Promise<MessageResponse> {
  return apiClient<MessageResponse>("/auth/resend-verification", {
    method: "POST",
    body: JSON.stringify({ email }),
  });
}

export function forgotPasswordApi(email: string): Promise<MessageResponse> {
  return apiClient<MessageResponse>("/auth/forgot-password", {
    method: "POST",
    body: JSON.stringify({ email }),
  });
}

export function resetPasswordApi(payload: {
  token: string;
  new_password: string;
}): Promise<MessageResponse> {
  return apiClient<MessageResponse>("/auth/reset-password", {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function listGoalsApi(includeArchived = false): Promise<GoalWithActions[]> {
  const qs = includeArchived ? "?include_archived=true" : "";
  return apiClient<GoalWithActions[]>(`/goals${qs}`);
}

export function createGoalApi(payload: CreateGoalPayload): Promise<GoalWithActions> {
  return apiClient<GoalWithActions>("/goals", {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function updateGoalApi(
  goalId: string,
  payload: UpdateGoalPayload
): Promise<GoalWithActions> {
  return apiClient<GoalWithActions>(`/goals/${goalId}`, {
    method: "PATCH",
    body: JSON.stringify(payload),
  });
}

export function archiveGoalApi(goalId: string): Promise<GoalWithActions> {
  return apiClient<GoalWithActions>(`/goals/${goalId}/archive`, {
    method: "POST",
  });
}

export function addActionApi(
  goalId: string,
  payload: AddActionPayload
): Promise<ActionItem> {
  return apiClient<ActionItem>(`/goals/${goalId}/actions`, {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function updateActionApi(
  actionId: string,
  payload: UpdateActionPayload
): Promise<ActionItem> {
  return apiClient<ActionItem>(`/actions/${actionId}`, {
    method: "PATCH",
    body: JSON.stringify(payload),
  });
}

export function archiveActionApi(actionId: string): Promise<ActionItem> {
  return apiClient<ActionItem>(`/actions/${actionId}/archive`, {
    method: "POST",
  });
}

export function listTicksApi(from?: string, to?: string): Promise<TickItem[]> {
  const params = new URLSearchParams();
  if (from) params.set("from", from);
  if (to) params.set("to", to);
  const qs = params.toString() ? `?${params.toString()}` : "";
  return apiClient<TickItem[]>(`/ticks${qs}`);
}

export function upsertTickApi(
  actionId: string,
  payload: { date?: string; status: TickStatus; notes?: string }
): Promise<TickItem> {
  return apiClient<TickItem>(`/actions/${actionId}/tick`, {
    method: "PUT",
    body: JSON.stringify(payload),
  });
}

export function undoTickApi(actionId: string, date?: string): Promise<UndoTickResponse> {
  const qs = date ? `?date=${encodeURIComponent(date)}` : "";
  return apiClient<UndoTickResponse>(`/actions/${actionId}/tick${qs}`, {
    method: "DELETE",
  });
}

export function listCoinLedgerApi(limit = 50, offset = 0): Promise<CoinLedgerEntry[]> {
  return apiClient<CoinLedgerEntry[]>(`/coins/ledger?limit=${limit}&offset=${offset}`);
}

export function listTodosApi(date?: string): Promise<ListTodosResponse> {
  const qs = date ? `?date=${encodeURIComponent(date)}` : "";
  return apiClient<ListTodosResponse>(`/todos${qs}`);
}

export function createTodoApi(payload: CreateTodoPayload): Promise<TodoItem> {
  return apiClient<TodoItem>("/todos", {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function updateTodoApi(
  todoId: string,
  payload: UpdateTodoPayload
): Promise<TodoItem> {
  return apiClient<TodoItem>(`/todos/${todoId}`, {
    method: "PATCH",
    body: JSON.stringify(payload),
  });
}

export function completeTodoApi(todoId: string): Promise<CompleteTodoResponse> {
  return apiClient<CompleteTodoResponse>(`/todos/${todoId}/complete`, {
    method: "POST",
  });
}

export function deleteTodoApi(todoId: string): Promise<void> {
  return apiClient<void>(`/todos/${todoId}`, {
    method: "DELETE",
  });
}


export function getDailyStatsApi(params?: {
  from?: string;
  to?: string;
  goal_id?: string;
}): Promise<import("./types").DailyStatsResponse> {
  const sp = new URLSearchParams();
  if (params?.from) sp.set("from", params.from);
  if (params?.to) sp.set("to", params.to);
  if (params?.goal_id) sp.set("goal_id", params.goal_id);
  const qs = sp.toString() ? `?${sp.toString()}` : "";
  return apiClient(`/stats/daily${qs}`);
}

export function getGoalsStatsApi(
  window = 30
): Promise<import("./types").GoalsStatsResponse> {
  return apiClient(`/stats/goals?window=${window}`);
}

export function getRadarStatsApi(
  goalId: string,
  days = 30
): Promise<import("./types").RadarStatsResponse> {
  return apiClient(
    `/stats/radar?goal_id=${encodeURIComponent(goalId)}&days=${days}`
  );
}

export function getHeatmapStatsApi(params?: {
  from?: string;
  to?: string;
}): Promise<import("./types").HeatmapStatsResponse> {
  const sp = new URLSearchParams();
  if (params?.from) sp.set("from", params.from);
  if (params?.to) sp.set("to", params.to);
  const qs = sp.toString() ? `?${sp.toString()}` : "";
  return apiClient(`/stats/heatmap${qs}`);
}

export function listRewardsApi(): Promise<import("./types").ListRewardsResponse> {
  return apiClient("/rewards");
}

export function getRewardPriceSuggestionApi(): Promise<
  import("./types").PriceSuggestionResponse
> {
  return apiClient("/rewards/price-suggestion");
}

export function createRewardApi(
  payload: import("./types").CreateRewardRequest
): Promise<import("./types").RewardItem> {
  return apiClient("/rewards", {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function updateRewardApi(
  rewardId: string,
  payload: import("./types").UpdateRewardRequest
): Promise<import("./types").RewardItem> {
  return apiClient(`/rewards/${rewardId}`, {
    method: "PATCH",
    body: JSON.stringify(payload),
  });
}

export function archiveRewardApi(
  rewardId: string
): Promise<import("./types").RewardItem> {
  return apiClient(`/rewards/${rewardId}/archive`, {
    method: "POST",
  });
}

export function redeemRewardApi(
  rewardId: string,
  idempotencyKey: string
): Promise<import("./types").RedeemRewardResponse> {
  return apiClient(`/rewards/${rewardId}/redeem`, {
    method: "POST",
    headers: {
      "Idempotency-Key": idempotencyKey,
    },
  });
}

export function listRewardRedemptionsApi(
  limit = 20,
  offset = 0
): Promise<import("./types").ListRedemptionsResponse> {
  return apiClient(`/rewards/redemptions?limit=${limit}&offset=${offset}`);
}

export function getDaySummaryApi(
  date?: string
): Promise<import("./types").DaySummaryResponse> {
  const qs = date ? `?date=${encodeURIComponent(date)}` : "";
  return apiClient(`/day-summary${qs}`);
}
