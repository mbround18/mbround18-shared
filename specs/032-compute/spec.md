# Feature Specification: mbr-hardware and mbr-compute, knowing the machine and placing AI work on it

**Feature Branch**: `032-compute`

**Created**: 2026-12-21

**Status**: Draft

**Input**: Owner request (2026-12-21), names chosen to fit the repository (the owner left naming open): "id also like to see if we can build the shared crate that does model cycling for one to many gpu's and cpus based on system capabilities like a -system crate which can return the capabiliteis and a -capabilities with an ai adapter sort of letting us build more services on this in the future without hqaving to revinent the wheel can we do that?"

## Context

Model cycling exists today, but narrowly. `mbr-imagegen`'s `GpuLock` (023) lets several local generators share **one** GPU:
- one job at a time;
- with exclusive residency, a generator taking the lock first makes the previous one release its models.

It knows nothing about the machine. The caller decides which card, whether the models fit, and whether a CPU could take the work instead. Every new service (lore in 029, the demo in 031, ThunderForge's local service) would otherwise answer those questions again.

This feature splits that into two shared crates.

1. **`mbr-hardware`** reports what the machine has:
   - GPUs: vendor, name, total and free memory, compute capability, supported number formats;
   - CPUs: cores, threads, instruction-set features;
   - system memory, and free disk where the model store lives.

   It only reports facts. Detection sits behind adapters, so other GPU vendors can be added later without changing callers.
2. **`mbr-compute`** places AI work on that machine:
   - A workload (a loaded model plus the jobs it runs) declares what it needs: a GPU with at least so much memory and these number formats, or any CPU with so much RAM, and whether it can fall back from one to the other.
   - A scheduler picks a device that fits.
   - Each device's models cycle: a device runs one job at a time, and when a new workload needs room, the least recently used resident on that device is released first.
   - The "AI adapter" is one trait a generator implements: declare needs, load onto a device, release, run a job.

   imagegen, videogen, textgen and svggen implement it once, and any later service gets placement and cycling for free.

It generalises `GpuLock` (one card, one permit, release callbacks) to many devices with capacity, and replaces hand-picked devices with placement from measured capabilities.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Ask the machine what it can do (Priority: P1)

A service starting up asks what the machine has, and gets a description it can log, show and decide on: each GPU with its memory and features, the CPU, the memory and the disk.

**Why this priority**: Every placement decision rests on it, and it is useful on its own (health pages, logs, the demo's run report).

**Independent Test**: On the owner's machine, the report lists the RTX 3090 Ti with 24 GB, its compute capability and free memory, the CPU's cores and features, and the system memory, matching the vendor tools. On a machine without a GPU or GPU driver, it reports CPUs only, with no error.

**Acceptance Scenarios**:

1. **Given** a machine with NVIDIA GPUs and drivers, **When** capabilities are read, **Then** each GPU is listed with name, total and free memory, compute capability and the number formats it supports.
2. **Given** no GPU, no driver, or a driver that fails, **When** capabilities are read, **Then** the report has no GPUs and says why, and the CPU and memory are still reported.
3. **Given** a report, **When** it is serialised, **Then** it is a stable, documented shape a service can return to other programs.
4. **Given** free memory changes, **When** capabilities are read again, **Then** the free figures are current.

---

### User Story 2 - Work goes where it fits (Priority: P1)

A service registers its AI workloads (the picture model, the clip model, the text model), each with what it needs. A job for one of them runs on a device that fits, without the service naming the device.

**Why this priority**: This is the "without reinventing the wheel" part: placement is decided once, in one place.

**Independent Test**: With simulated machines (one 24 GB GPU; two GPUs of 24 and 12 GB; CPU only), register workloads with different needs and run jobs. Each lands on a device that fits; one that fits nowhere is refused with what it needed and what exists.

**Acceptance Scenarios**:

1. **Given** two GPUs, **When** a workload needs 16 GB, **Then** it is placed on a GPU with room, never the smaller card.
2. **Given** a workload that allows CPU fallback and no GPU with room, **When** a job arrives, **Then** it runs on the CPU and the result says where it ran.
3. **Given** a workload that needs a feature no device has (for example fp8 support), **When** it is registered, **Then** it is refused, naming the missing feature.
4. **Given** a preferred device set by the caller, **When** it fits, **Then** it is used; when it doesn't, the caller gets a clear error rather than a silent move.

---

### User Story 3 - Models cycle on each device (Priority: P1)

The picture, clip and text models don't all fit on one card at once. When a job needs a model that isn't loaded, room is made by releasing the models that were used least recently on that device, then the model loads and the job runs. On a machine with two cards, models that fit side by side stay loaded.

**Why this priority**: The owner asked for model cycling on one to many GPUs and CPUs, and ThunderForge's service needs it.

**Independent Test**: With test workloads that report their memory and count their loads and releases, run a sequence of jobs on simulated one- and two-GPU machines. Releases happen only when needed, least recently used first; no device is ever over its budget; jobs on different devices run at the same time.

**Acceptance Scenarios**:

1. **Given** a device with room for the next model, **When** its job arrives, **Then** nothing is released.
2. **Given** a device without room, **When** a job arrives, **Then** the least recently used residents are released until it fits, and only then is it loaded.
3. **Given** two devices, **When** jobs for workloads placed on different devices arrive together, **Then** they run in parallel.
4. **Given** a device running a job, **When** another job for it arrives, **Then** it waits in order or is refused at once with `busy`, as the caller chose, as `GpuLock` does today.
5. **Given** a resident model is running a job, **When** room is needed, **Then** it is never released mid-job.

---

### User Story 4 - The existing generators use it (Priority: P2)

The image, video, text and SVG local generators implement the AI adapter, so a service can register any of them and get placement and cycling. Code that uses `GpuLock` today keeps working.

**Why this priority**: It pays off once the generators are on it; ThunderForge's service and the demo depend on that.

**Independent Test**: Register the local image and video generators with the scheduler on the owner's card; run picture, clip, picture; the models cycle with no out-of-memory error, matching today's exclusive `GpuLock` behaviour. The existing `GpuLock` tests pass.

**Acceptance Scenarios**:

1. **Given** the local generators, **When** registered, **Then** their needs are declared from their models (for example the 13B clip model's larger budget).
2. **Given** existing code using `GpuLock`, **When** built against the new release, **Then** it works unchanged.

### Edge Cases

- A model uses more memory than it declared: the load fails with `out_of_memory`, the device's account is corrected from the measured use, and the next attempt releases more first.
- Something outside the scheduler uses the GPU (the desktop, another program): free memory is read before loading, not assumed from the total.
- A GPU disappears or its driver resets mid-run: its workloads report the loss, the device is marked unavailable, and placements move to devices that remain.
- A release doesn't finish (a stuck worker): the wait is bounded, the device is marked unhealthy, and the caller gets an error rather than a hang.
- A second scheduler (another process, for example a second account's worker) tries to use a GPU a scheduler already owns: it is refused at start-up with a clear `device_claimed` error naming the device and the owning process, never an out-of-memory failure later. One process serving several tenants, with one scheduler, is the supported design (ThunderForge's preference, 2026-12-21).
- Many small CPU jobs: CPU devices run as many jobs at once as their threads and memory allow, not one at a time.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: `mbr-hardware` MUST report GPUs (vendor, name, index, total and free memory, compute capability, supported number formats), CPUs (model, cores, threads, instruction-set features), system memory (total and free) and free disk for a given path.
- **FR-002**: `mbr-hardware` MUST put each kind of detection behind an adapter, ship one for NVIDIA GPUs and one for CPUs and memory, and allow more to be added without changing callers.
- **FR-003**: `mbr-hardware` MUST NOT fail when a GPU, its driver or its management library is missing; it reports what it could not read and why.
- **FR-004**: `mbr-hardware`'s report MUST serialise to a stable, documented shape, and MUST offer a test double for simulated machines.
- **FR-005**: `mbr-compute` MUST let a workload declare its needs: device kind (GPU, CPU, either with preference), memory, required number formats or features, and whether it can share a device.
- **FR-006**: `mbr-compute` MUST place each workload on a device that meets its needs, honour a caller's preferred device, and refuse with the needs and the available devices when nothing fits.
- **FR-007**: `mbr-compute` MUST keep a memory budget per device (from free memory, less a configurable reserve), load a workload only when it fits, and release least recently used idle residents to make room.
- **FR-008**: `mbr-compute` MUST never release a model while it is running a job, and MUST run jobs on different devices in parallel.
- **FR-009**: Each GPU device MUST run one job at a time by default, with the wait-or-`busy` choice `GpuLock` has; CPU devices MUST run as many jobs as their configured capacity allows.
- **FR-010**: The AI adapter MUST be one trait a generator implements: declare needs, load onto a given device, release, report measured memory, and run a job with cancellation.
- **FR-011**: `mbr-compute` MUST correct its accounting from measured memory after a load, and recover from `out_of_memory` by releasing more and retrying once.
- **FR-012**: `mbr-compute` MUST report each device's residents, budget, use and queue, for health pages and the demo's report, and emit spans for placement, load, release and job runs.
- **FR-013**: `mbr-imagegen`, `mbr-videogen` and (when it lands) `mbr-textgen` local generators MUST implement the AI adapter; `GpuLock` MUST keep working for existing callers, and SHOULD become a thin layer over the new crate.
- **FR-014**: Both crates MUST meet the constitution: no `unsafe` in the crates (a dependency's FFI behind a feature is acceptable, as candle's CUDA is), errors with stable codes, pedantic lints, no default features.
- **FR-014a**: A scheduler MUST claim the devices it schedules with a machine-wide claim that ends when its process ends (including a crash); a second scheduler claiming a claimed device MUST be refused at once with `device_claimed`, naming the device and the owner. The documentation MUST say that one process serving several tenants is the supported way to share a machine.
- **FR-015**: Scheduling behaviour MUST be testable without a GPU, through simulated devices and test workloads.

### Key Entities

- **System report**: the machine's devices and resources at a moment, with what could not be read.
- **Device**: a GPU or the CPU, with its kind, memory, features and health.
- **Needs**: what a workload requires of a device.
- **Workload**: a registered AI adapter (a model and its jobs), with its needs and its placement.
- **Residency**: which workloads are loaded on a device, their measured memory and last use.
- **Scheduler**: placement, per-device budgets, cycling and queues.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: On the owner's machine the report matches the vendor tools' GPU name, memory (within 1 %) and compute capability, and reads in under a second.
- **SC-002**: On a machine with no GPU the report succeeds and lists the CPU and memory.
- **SC-003**: Across simulated one-GPU, two-GPU and CPU-only machines, a test suite of job sequences never exceeds a device's budget, never releases a running model, and releases only when needed.
- **SC-004**: On the owner's card, picture, clip and text jobs interleaved ten times run with no out-of-memory error, and each switch costs no more than today's exclusive `GpuLock` switch.
- **SC-005**: A new service registers an existing generator and gets placement and cycling by implementing nothing beyond the generator's own adapter.
- **SC-006**: Existing `GpuLock` users and their tests work unchanged.

## Assumptions

- One scheduler per device: the service (ThunderForge's local AI suite worker, which serves all of a machine's paired keys, or the demo) owns the GPUs it schedules. A second scheduler is refused cleanly (FR-014a); sharing a device between schedulers is not supported.
- NVIDIA is the only GPU vendor detected in the first version; the adapter design leaves room for others.
- GPU detection reads the vendor's management library when present; when absent, GPUs that the compute runtime can open may still be listed with less detail. Research picks the method.
- Memory needs are declared from measurements made in earlier specs (for example the 2B and 13B clip models' peaks), then corrected from measured use.
- Splitting one model across several GPUs is out of scope; each workload runs on one device.
- ThunderForge's service and the demo (031) are the first consumers; 029 and 030 do not wait for this spec, and adopt it when it lands.
