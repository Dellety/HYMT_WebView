<script lang="ts">
  // 引擎加载/卸载控制 + 状态指示器。
  // 订阅 engine://status 事件实时更新。

  import { createEngineStatusStore } from "../events";
  import { engineStart, engineStop } from "../api";

  // 紧凑模式：缩小按钮和文字
  export let compact = false;

  // 创建状态 store 并在组件卸载时清理监听
  const [statusStore, cleanup] = createEngineStatusStore();
  // 注意：Svelte 响应式语句里不要写类型注解（类型在编译后被擦除，
  // 会导致运行时引用未定义的标识符）。靠类型推断即可。
  $: status = $statusStore;

  // 操作进行中标志：防止重复点击
  let pending = false;

  async function handleToggle() {
    if (pending) return;
    pending = true;
    try {
      if (status.kind === "ready") {
        await engineStop();
      } else if (status.kind === "stopped" || status.kind === "error") {
        await engineStart();
      }
      // loading 状态下按钮禁用，不会进这里
    } catch (e) {
      console.error("引擎操作失败:", e);
    } finally {
      pending = false;
    }
  }

  // 慢启动检测：loading 状态超过 30 秒，提示用户可能正在等待安全软件审核。
  // 企业/受控环境下首次运行 llama-server 时，安全软件会扫描挂起十几分钟。
  let loadingSince = 0; // loading 开始的时间戳，0 表示未在 loading
  let slowStart = false; // 是否已进入"慢启动"提示
  let slowTimer: ReturnType<typeof setTimeout> | null = null;

  function resetLoadingTimer() {
    if (slowTimer) {
      clearTimeout(slowTimer);
      slowTimer = null;
    }
    slowStart = false;
  }

  // 状态变化时管理计时器
  $: if (status.kind === "loading") {
    if (loadingSince === 0) {
      loadingSince = Date.now();
      resetLoadingTimer();
      // 30 秒后切换到慢启动提示
      slowTimer = setTimeout(() => {
        slowStart = true;
      }, 30_000);
    }
  } else {
    loadingSince = 0;
    resetLoadingTimer();
  }

  // 根据状态派生 UI 属性
  $: dotColor = {
    stopped: "bg-slate-400",
    loading: "bg-amber-400 animate-pulse",
    ready: "bg-emerald-500",
    error: "bg-rose-500",
  }[status.kind];

  $: label = {
    stopped: "启动引擎",
    loading: "启动中…",
    ready: "卸载引擎",
    error: "重启引擎",
  }[status.kind];

  // loading 状态下，慢启动时切换到更友好的提示
  $: statusText = (() => {
    if (status.kind === "loading" && slowStart) {
      return "正在等待系统审核…（首次启动可能需 10-20 分钟，请耐心等候）";
    }
    return {
      stopped: "引擎未运行",
      loading: "正在启动引擎…",
      ready: "引擎就绪",
      error: "引擎异常",
    }[status.kind] as string;
  })();

  $: disabled = status.kind === "loading" || pending;

  // 组件卸载时清理事件监听和计时器
  import { onMount, onDestroy } from "svelte";
  onMount(() => {});
  onDestroy(() => {
    cleanup();
    if (slowTimer) clearTimeout(slowTimer);
  });
</script>

<div class="flex items-center {compact ? 'gap-1.5' : 'gap-2'}">
  <!-- 状态指示灯 -->
  <div
    class="rounded-full {dotColor} shadow-sm {compact ? 'h-2 w-2' : 'h-2.5 w-2.5'}"
    title={statusText}
    aria-label={statusText}
  ></div>

  <!-- 状态文字（紧凑模式下隐藏，仅靠指示灯+按钮 title 表达）-->
  {#if !compact}
    <span class="text-xs text-slate-600 select-none">
      {statusText}
      {#if status.kind === "error" && status.message}
        <span class="text-rose-500" title={status.message}>⚠</span>
      {/if}
    </span>
  {/if}

  <!-- 操作按钮 -->
  <button
    class="font-medium rounded transition-colors
           disabled:opacity-50 disabled:cursor-not-allowed
           {compact ? 'px-2 py-0.5 text-[11px]' : 'px-3 py-1 text-xs'}
           {status.kind === 'ready'
      ? 'bg-rose-50 text-rose-600 hover:bg-rose-100 border border-rose-200'
      : 'bg-blue-50 text-blue-600 hover:bg-blue-100 border border-blue-200'}"
    on:click={handleToggle}
    {disabled}
    title={status.kind === 'error' && status.message ? status.message : statusText}
  >
    {label}
  </button>
</div>
