<script lang="ts">
	import { cellsOf, type Ship } from '$lib/fleet';
	import { Board } from '$lib/state.svelte';
	import { Crosshair, Ship as ShipIcon } from 'lucide-svelte';

	let {
		class: className,
		board,
		callback,
		tappable = board.isOpponent,
		selected = null
	}: {
		class: string;
		board: Board;
		callback: (i: number, j: number) => void;
		tappable?: boolean; // shows a pressed state (opponent board, or own board while placing)
		selected?: Ship | null; // the ship being moved, highlighted
	} = $props();

	let picked = $derived(new Set((selected ? cellsOf(selected) : []).map(([r, c]) => r * 10 + c)));
</script>

<div class="grid grid-cols-10 ml-4">
	{#each [1, 2, 3, 4, 5, 6, 7, 8, 9, 10] as i}
		<div class="text-center">{i}</div>
	{/each}
</div>

<div class="{className} flex flex-row">
	<div class="grid grid-rows-10 items-center mr-1">
		{#each ['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J'] as i}
			<div class="text">{i}</div>
		{/each}
	</div>
	<div
		class="grid grid-cols-10 gap-0.5 lg:gap-1 bg-primary-content p-1 lg:p-1.5 rounded-lg size-full"
	>
		{#each board.board as row, i}
			{#each row as cell, j}
				<button
					class="aspect-square {picked.has(i * 10 + j)
						? 'bg-warning ring-2 ring-base-content z-10'
						: cell === 'm'
							? 'bg-secondary'
							: cell === 'h'
								? 'bg-accent'
								: 'bg-primary'} flex items-center justify-center touch-manipulation {!tappable
						? 'cursor-default'
						: 'active:brightness-75 active:ring-2 active:ring-base-content active:z-10'}"
					aria-label="{'ABCDEFGHIJ'[i]}{j + 1}"
					onclick={() => callback(i, j)}
				>
					{#if cell === 's'}
						<ShipIcon
							class="size-3/5 {picked.has(i * 10 + j)
								? 'text-warning-content'
								: 'text-primary-content'}"
						/>
					{:else if cell === 'h'}
						<Crosshair class="size-3/5 text-accent-content" />
					{/if}
				</button>
			{/each}
		{/each}
	</div>
</div>
