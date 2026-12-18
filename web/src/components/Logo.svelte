<script lang="ts">
  /** The mark: a microphone in a film frame. */
  let { size = 1.6 }: { size?: number } = $props()
</script>

<svg width="{size}rem" height="{size}rem" viewBox="0 0 32 32" aria-hidden="true">
  <defs>
    <linearGradient id="logo-g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#ff7a93" />
      <stop offset="1" stop-color="#ffb547" />
    </linearGradient>
  </defs>
  <rect x="1" y="1" width="30" height="30" rx="8" fill="url(#logo-g)" />
  <g fill="#1b0d12">
    <rect x="4" y="5" width="2.5" height="3" rx="0.6" />
    <rect x="4" y="14.5" width="2.5" height="3" rx="0.6" />
    <rect x="4" y="24" width="2.5" height="3" rx="0.6" />
    <rect x="25.5" y="5" width="2.5" height="3" rx="0.6" />
    <rect x="25.5" y="14.5" width="2.5" height="3" rx="0.6" />
    <rect x="25.5" y="24" width="2.5" height="3" rx="0.6" />
    <rect x="13" y="6" width="6" height="11.5" rx="3" />
  </g>
  <path d="M10.5 14.5a5.5 5.5 0 0 0 11 0M16 20v4.5M12.5 25.5h7" stroke="#1b0d12" stroke-width="2" fill="none" stroke-linecap="round" />
</svg>
