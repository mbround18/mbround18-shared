# The music server: acestep.cpp (MIT), built for NVIDIA cards. The models are mounted, not copied.
FROM nvidia/cuda:13.5.1-devel-ubuntu24.04 AS builder
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates cmake git ninja-build \
    && rm -rf /var/lib/apt/lists/*
ARG ACESTEP_COMMIT=dea01b490beb0a58dfd6d4b8d37bfb8392236176
WORKDIR /src
RUN git init -q . \
    && git remote add origin https://github.com/ServeurpersoCom/acestep.cpp \
    && git fetch -q --depth 1 origin "$ACESTEP_COMMIT" \
    && git checkout -q FETCH_HEAD \
    && git submodule update -q --init --recursive --depth 1
ARG JOBS=6
# The cards to build for: GTX 16 and RTX 20 (75), 30 (86), 40 (89) and 50 (120).
ARG CUDA_ARCHITECTURES=75;86;89;120
# GGML_NATIVE is off so the image runs on any x86-64 machine with AVX2.
RUN cmake -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=Release \
        -DGGML_CUDA=ON -DGGML_NATIVE=OFF -DBUILD_SHARED_LIBS=OFF \
        "-DCMAKE_CUDA_ARCHITECTURES=$CUDA_ARCHITECTURES" \
    && cmake --build build --target ace-server -j "$JOBS" \
    && install -D build/ace-server /out/ace-server

FROM nvidia/cuda:13.5.1-runtime-ubuntu24.04
RUN apt-get update \
    && apt-get install -y --no-install-recommends curl libgomp1 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 music
COPY --from=builder /out/ace-server /usr/local/bin/ace-server
USER music
EXPOSE 8080
HEALTHCHECK --interval=5s --timeout=3s --start-period=30s --retries=12 \
    CMD curl -fsS http://127.0.0.1:8080/health || exit 1
ENTRYPOINT ["ace-server", "--models", "/models", "--host", "0.0.0.0", "--port", "8080"]
