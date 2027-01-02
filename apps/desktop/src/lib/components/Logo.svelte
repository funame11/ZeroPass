<script lang="ts">
  // The icon of the application, drawn as src-tauri/icons/icon.svg is.
  let { size = 26 }: { size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 1024 1024" aria-hidden="true">
  <rect x="32" y="32" width="960" height="960" rx="224" fill="#1d4ed8" />
  <path
    fill="#fff"
    fill-rule="evenodd"
    d="M512 176C350 176 262 316 262 512S350 848 512 848 762 708 762 512 674 176 512 176ZM512 336a92 92 0 0 1 50 169l34 167a16 16 0 0 1-16 19H444a16 16 0 0 1-16-19l34-167a92 92 0 0 1 50-169Z"
  />
</svg>

<style>
  svg {
    display: block;
    flex: none;
  }
</style>
