// Opens a Squads v4 proposal that claims the delegation program's protocol
// fees. Only the program's upgrade authority can claim, and the fees are paid
// to it, so the claim runs from the Squads vault that holds that authority.
//
// Every input arrives through the environment (see
// ../workflows/propose-protocol-fees-claim.yml).

import fs from "node:fs";
import * as multisig from "@sqds/multisig";
import {
  ComputeBudgetProgram,
  Connection,
  Keypair,
  PublicKey,
  TransactionInstruction,
  TransactionMessage,
  VersionedTransaction,
} from "@solana/web3.js";

const DLP_ID = new PublicKey("DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh");
const LOADER_ID = new PublicKey("BPFLoaderUpgradeab1e11111111111111111111111");
const PROTOCOL_CLAIM_FEES = Buffer.from([12, 0, 0, 0, 0, 0, 0, 0]); // DlpDiscriminator::ProtocolClaimFees
const INITIATE = 1; // Squads v4 permission bit

function env(name) {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is required`);
  return value;
}

function fail(message) {
  console.error(`::error::${message}`);
  process.exit(1);
}

const sol = (lamports) => `${(Number(lamports) / 1e9).toFixed(9)} SOL`;

const connection = new Connection(env("RPC_URL"), "confirmed");
const proposer = Keypair.fromSecretKey(Uint8Array.from(JSON.parse(env("PROPOSER_KEYPAIR"))));
const multisigPda = new PublicKey(env("MULTISIG"));
const vaultIndex = Number(process.env.VAULT_INDEX || 0);
const dryRun = process.env.DRY_RUN === "true";

const [vaultPda] = multisig.getVaultPda({ multisigPda, index: vaultIndex });
const [feesVault] = PublicKey.findProgramAddressSync([Buffer.from("fees-vault")], DLP_ID);
const [programData] = PublicKey.findProgramAddressSync([DLP_ID.toBuffer()], LOADER_ID);

const claimIx = new TransactionInstruction({
  programId: DLP_ID,
  data: PROTOCOL_CLAIM_FEES,
  keys: [
    { pubkey: vaultPda, isSigner: true, isWritable: true },
    { pubkey: feesVault, isSigner: false, isWritable: true },
    { pubkey: programData, isSigner: false, isWritable: false },
  ],
});

function transaction(payerKey, instructions, recentBlockhash = PublicKey.default.toBase58()) {
  return new VersionedTransaction(
    new TransactionMessage({ payerKey, recentBlockhash, instructions }).compileToV0Message(),
  );
}

// Signatures are skipped, so the vault can stand in as the signer it will be
// when Squads executes.
async function simulate(label, payerKey, instructions, addresses = []) {
  const { value } = await connection.simulateTransaction(transaction(payerKey, instructions), {
    sigVerify: false,
    replaceRecentBlockhash: true,
    accounts: { encoding: "base64", addresses: addresses.map((address) => address.toBase58()) },
  });
  if (value.err) {
    console.error((value.logs ?? []).join("\n"));
    fail(`Simulated ${label} failed: ${JSON.stringify(value.err)}`);
  }
  return value;
}

// Polls rather than subscribing: on an RPC whose websocket doesn't connect,
// web3.js's confirmTransaction never lets Node exit.
async function confirm(signature, lastValidBlockHeight) {
  for (;;) {
    const { value: [status] } = await connection.getSignatureStatuses([signature]);
    if (status?.err) fail(`Proposal failed on-chain (${signature}): ${JSON.stringify(status.err)}`);
    if (["confirmed", "finalized"].includes(status?.confirmationStatus)) return;
    if ((await connection.getBlockHeight("confirmed")) > lastValidBlockHeight) {
      fail(`Proposal ${signature} expired before it confirmed`);
    }
    await new Promise((resolve) => setTimeout(resolve, 1000));
  }
}

// --- preflight: read-only checks before anything is spent -------------------

const ms = await multisig.accounts.Multisig.fromAccountAddress(connection, multisigPda);
const member = ms.members.find((m) => m.key.equals(proposer.publicKey));
if (!member || (member.permissions.mask & INITIATE) === 0) {
  fail(`Proposer ${proposer.publicKey.toBase58()} is not a member of ${multisigPda.toBase58()} with Initiate permission`);
}

// ProgramData is a u32 tag, a u64 slot and an Option<Pubkey> upgrade authority.
const { data } = (await connection.getAccountInfo(programData)) ?? fail(`No ProgramData at ${programData.toBase58()}`);
const authority = data[12] === 1 ? new PublicKey(data.subarray(13, 45)) : null;
if (!authority?.equals(vaultPda)) {
  fail(`Upgrade authority is ${authority?.toBase58() ?? "none (immutable)"}, expected Squads vault ${vaultPda.toBase58()}`);
}

// --- simulate the claim exactly as the vault would run it -------------------

const balance = await connection.getBalance(feesVault);
const claim = await simulate("claim", vaultPda, [claimIx], [feesVault]);
const claimable = balance - claim.accounts[0].lamports;
if (claimable <= 0) fail(`Nothing to claim: ${feesVault.toBase58()} holds ${sol(balance)}, its rent reserve`);
console.log(`Simulated claim succeeded: ${sol(claimable)} from ${feesVault.toBase58()} to ${vaultPda.toBase58()}`);

// --- propose ----------------------------------------------------------------

const transactionIndex = BigInt(ms.transactionIndex.toString()) + 1n;
const proposalIxs = [
  ComputeBudgetProgram.setComputeUnitPrice({ microLamports: Number(process.env.COMPUTE_UNIT_PRICE || 50_000) }),
  multisig.instructions.vaultTransactionCreate({
    multisigPda,
    transactionIndex,
    creator: proposer.publicKey,
    vaultIndex,
    ephemeralSigners: 0,
    transactionMessage: new TransactionMessage({
      payerKey: vaultPda,
      recentBlockhash: PublicKey.default.toBase58(), // replaced by Squads at execution
      instructions: [claimIx],
    }),
    memo: process.env.PROPOSAL_NAME || undefined,
  }),
  multisig.instructions.proposalCreate({ multisigPda, transactionIndex, creator: proposer.publicKey }),
];
await simulate("proposal", proposer.publicKey, proposalIxs);

let title = `Dry run: proposal #${transactionIndex} not created`;
if (!dryRun) {
  const latest = await connection.getLatestBlockhash();
  const tx = transaction(proposer.publicKey, proposalIxs, latest.blockhash);
  tx.sign([proposer]);
  const signature = await connection.sendTransaction(tx, { maxRetries: 10 });
  await confirm(signature, latest.lastValidBlockHeight);
  title = `Squads proposal #${transactionIndex} opened (${signature})`;
}
console.log(title);

if (process.env.GITHUB_STEP_SUMMARY) {
  fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, [
    `### ${title}`,
    "",
    "| | |",
    "|---|---|",
    `| Claimable | ${sol(claimable)} |`,
    `| Protocol fees vault | \`${feesVault.toBase58()}\` |`,
    `| Multisig / vault (recipient) | \`${multisigPda.toBase58()}\` / \`${vaultPda.toBase58()}\` |`,
    "",
  ].join("\n"));
}
