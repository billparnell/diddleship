<script lang="ts">
	import Board from '$lib/board.svelte';
	import Header from '$lib/header.svelte';
	import Join from '$lib/join.svelte';
	import { State } from '$lib/state.svelte';
	import { Users } from 'lucide-svelte';

	let gameState = $state(new State());

	function leaveRoom() {
		gameState.socket.emit('leave');
		gameState = new State();
	}

	// During play the board you tap goes first on phones, so firing needs no scroll.
	let playing = $derived(!gameState.hasNotStarted());
</script>

<div class="min-h-screen bg-base-300 py-4 px-3 sm:py-8 sm:px-6 lg:px-8 text-lg">
	<div class="max-w-7xl mx-auto">
		<Header />

		<main class="bg-base-100 shadow-xl rounded-xl overflow-hidden">
			<div class="p-3 sm:p-6 space-y-6">
				<div class="flex flex-col gap-3 sm:flex-row sm:justify-between sm:items-center">
					<h2
						class="text-xl sm:text-2xl font-semibold rounded-full bg-base-300 py-3 px-6 text-center sm:text-left"
					>
						{gameState.status()}
					</h2>
					{#if gameState.room}
						<div class="flex flex-row items-center gap-3">
							<button
								class="h-14 rounded-full bg-base-300 px-4 uppercase font-mono font-bold tracking-wide text-xl tooltip tooltip-bottom"
								data-tip="Copy"
								onclick={() => navigator.clipboard.writeText(gameState.room)}
							>
								{gameState.room}
							</button>
							<div class="h-14 rounded-full bg-base-300 px-4 flex items-center gap-2">
								<div
									class="size-3 bg-green-500 rounded-full shadow-[0_0_10px] shadow-green-500"
								></div>
								<div class="font-mono font-bold">{gameState.users}</div>
								<Users />
							</div>
							<button class="btn btn-error h-14 min-h-14 text-xl ml-auto" onclick={leaveRoom}
								>Leave</button
							>
						</div>
					{/if}
				</div>

				<div class="grid md:grid-cols-2 gap-8">
					<div>
						<h3 class="text-lg font-medium mb-2">Your Board</h3>

						<Board
							class={gameState.turn < 0 ? 'scale-[1.01]' : 'opacity-60'}
							board={gameState.playerBoard}
							callback={(i, j) => gameState.tapOwnBoard(i, j)}
							tappable={gameState.canEdit()}
							selected={gameState.playerBoard.ships[gameState.selected] ?? null}
						/>

						{#if gameState.hasNotStarted()}
							<div class="mt-4 space-y-3">
								{#if gameState.canEdit()}
									<p class="text-base-content/80">Tap a ship, then tap where it should go.</p>
									<div class="grid grid-cols-2 gap-3">
										<button
											class="btn btn-neutral h-14 min-h-14 text-xl"
											onclick={() => gameState.shuffle()}>Shuffle</button
										>
										<button
											class="btn btn-neutral h-14 min-h-14 text-xl"
											onclick={() => gameState.turnSelected()}>Turn</button
										>
									</div>
									{#if gameState.room}
										<button
											class="btn btn-success w-full h-14 min-h-14 text-xl"
											onclick={() => gameState.lockIn()}>Ready</button
										>
									{/if}
								{:else if gameState.ready}
									<button
										class="btn btn-outline w-full h-14 min-h-14 text-xl"
										onclick={() => gameState.changeShips()}>Change ships</button
									>
								{/if}
								{#if gameState.message}
									<p class="text-warning font-semibold" role="status" aria-live="polite">
										{gameState.message}
									</p>
								{/if}
							</div>
						{/if}
					</div>
					<div class={playing ? 'order-first md:order-none' : ''}>
						<h3 class="text-lg font-medium mb-2">Opponent's Board</h3>
						<div class="relative">
							<Board
								class={gameState.turn >= 0 ? 'scale-[1.01]' : 'opacity-60'}
								board={gameState.opponentBoard}
								callback={(i, j) => gameState.attack(i, j)}
							/>

							{#if gameState.phase === 'gameover'}
								<div
									class="absolute inset-0 flex items-center justify-center bg-black bg-opacity-50 pointer-events-none"
								>
									<div class="p-6 bg-base-300 rounded-xl text-center">
										<h3 class="text-2xl font-semibold">Game Over</h3>
										<p class="text-lg">
											{gameState.turn >= 0 ? 'You win!' : 'You lose!'}
										</p>
										<div class="mt-4 flex flex-wrap justify-center gap-3">
											<button
												class="btn btn-primary h-14 min-h-14 text-lg pointer-events-auto"
												onclick={() => gameState.playAgain()}
											>
												Play Again
											</button>
											<button
												class="btn btn-secondary h-14 min-h-14 text-lg pointer-events-auto"
												onclick={leaveRoom}>Leave</button
											>
										</div>
									</div>
								</div>
							{/if}
							{#if gameState.hasNotStarted()}
								<Join
									class="absolute top-[24px] left-[15px] w-[calc(100%-15px)] h-[calc(100%-24px)]"
									roomCode={gameState.room}
									createRoom={() => gameState.createRoom()}
									joinRoom={(code) => gameState.joinRoom(code)}
									{leaveRoom}
								/>
							{/if}
						</div>
					</div>
				</div>
			</div>
		</main>

		<footer class="mt-8 text-center text-base-content/60">
			<p>Diddleship</p>
		</footer>
	</div>
</div>
