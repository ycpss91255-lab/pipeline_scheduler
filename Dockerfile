ARG BASE_IMAGE="ubuntu:24.04"
ARG RUNTIME_IMAGE="ros:humble-ros-core"
ARG TEST_TOOLS_IMAGE

# hadolint ignore=DL3006
FROM ${BASE_IMAGE} AS sys

ARG TZ="Asia/Taipei"
ARG APT_MIRROR_UBUNTU="tw.archive.ubuntu.com"
ARG DEBIAN_FRONTEND=noninteractive
ARG BASE_IMAGE
ARG BASE_IMAGE_DIGEST=""

SHELL ["/bin/bash", "-x", "-euo", "pipefail", "-c"]

COPY --chmod=0755 .base/dist/script/docker/build/apt-retry.sh /usr/local/libexec/base/apt-retry.sh
COPY .base/dist/script/docker/build/80-base-retries /etc/apt/apt.conf.d/80-base-retries

RUN sed -i "s@archive.ubuntu.com@${APT_MIRROR_UBUNTU}@g" /etc/apt/sources.list || true; \
    /usr/local/libexec/base/apt-retry.sh 4 15 -- apt-get install -y --no-install-recommends \
        tzdata \
        locales \
        && \
    apt-get clean && \
    rm -rf /var/lib/apt/lists/* && \
    sed -i 's/^# *en_US.UTF-8/en_US.UTF-8/' /etc/locale.gen && \
    locale-gen && \
    update-locale LANG="en_US.UTF-8" && \
    ln -snf /usr/share/zoneinfo/"${TZ}" /etc/localtime && echo "${TZ}" > /etc/timezone && \
    mkdir -p /usr/local/share/base && \
    _ref_digest=""; \
    case "${BASE_IMAGE}" in \
      *@sha256:*) _ref_digest="sha256:${BASE_IMAGE##*@sha256:}" ;; \
    esac; \
    { \
      echo "base_image_ref=${BASE_IMAGE}"; \
      if [ -n "${_ref_digest}" ]; then \
        echo "base_image_pin=digest"; \
      else \
        echo "base_image_pin=none"; \
      fi; \
      echo "base_image_digest=${BASE_IMAGE_DIGEST}"; \
      sed -n 's/^PRETTY_NAME=/base_os=/p' /etc/os-release; \
    } > /usr/local/share/base/base-image.env && \
    dpkg-query -W > /usr/local/share/base/packages.txt

LABEL org.opencontainers.image.base.name="${BASE_IMAGE}" \
      org.opencontainers.image.base.digest="${BASE_IMAGE_DIGEST}"

ENV LC_ALL="en_US.UTF-8"
ENV LANG="en_US.UTF-8"
ENV LANGUAGE="en_US:en"
ENV TZ="${TZ}"

FROM sys AS rust-base

ARG DEBIAN_FRONTEND=noninteractive

SHELL ["/bin/bash", "-x", "-euo", "pipefail", "-c"]

RUN /usr/local/libexec/base/apt-retry.sh 4 15 -- apt-get dist-upgrade -y \
        -o Dpkg::Options::="--force-confdef" \
        -o Dpkg::Options::="--force-confold" \
        && \
    /usr/local/libexec/base/apt-retry.sh 4 15 -- apt-get install -y --no-install-recommends \
        python3-pip \
        python3-vcstool \
        git \
        "ros-${ROS_DISTRO}-rosidl-generator-rs" \
        && \
    apt-get clean && \
    rm -rf /var/lib/apt/lists/* && \
    pip3 install --no-cache-dir colcon-cargo colcon-ros-cargo && \
    dpkg-query -W > /usr/local/share/base/packages.txt

ARG RUST_VERSION="1.85.0"
ARG CARGO_AMENT_BUILD_VERSION="0.1.11"
ENV RUSTUP_HOME="/opt/rust/rustup" \
    CARGO_HOME="/opt/rust/cargo"
ENV PATH="${CARGO_HOME}/bin:${PATH}"
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | \
        sh -s -- -y --no-modify-path --profile minimal \
            --default-toolchain "${RUST_VERSION}" --component rustfmt,clippy && \
    cargo install --locked "cargo-ament-build@${CARGO_AMENT_BUILD_VERSION}" && \
    rm -rf "${CARGO_HOME}/registry" "${CARGO_HOME}/git" && \
    mkdir -m 0777 "${CARGO_HOME}/registry" "${CARGO_HOME}/git" && \
    touch "${CARGO_HOME}/.package-cache" "${CARGO_HOME}/.package-cache-mutate" && \
    chmod 0666 "${CARGO_HOME}/.package-cache" "${CARGO_HOME}/.package-cache-mutate" && \
    mkdir -m 1777 /opt/rust/cargo-db && \
    if [ -f "${CARGO_HOME}/.global-cache" ]; then \
        mv "${CARGO_HOME}/.global-cache" /opt/rust/cargo-db/.global-cache; \
    else \
        touch /opt/rust/cargo-db/.global-cache; \
    fi && \
    chmod 0666 /opt/rust/cargo-db/.global-cache && \
    ln -s /opt/rust/cargo-db/.global-cache "${CARGO_HOME}/.global-cache" && \
    chmod 0755 "${CARGO_HOME}" && \
    chmod -R go-w "${CARGO_HOME}/bin" && \
    find "${CARGO_HOME}" -maxdepth 1 -type f \
        ! -name .package-cache ! -name .package-cache-mutate \
        -exec chmod go-w {} +

ENV CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS="fallback"

ENTRYPOINT []

FROM rust-base AS devel-base

ARG DEBIAN_FRONTEND=noninteractive

SHELL ["/bin/bash", "-x", "-euo", "pipefail", "-c"]

ARG USER_NAME="user"
ARG USER_GID=1000
ARG USER_UID=1000
ARG USER_GROUP="user"
RUN if getent group "${USER_GID}" >/dev/null; then \
        groupmod -n "${USER_GROUP}" "$(getent group "${USER_GID}" | cut -d: -f1)"; \
    else \
        groupadd -g "${USER_GID}" "${USER_GROUP}"; \
    fi && \
    if getent passwd "${USER_UID}" >/dev/null; then \
        usermod -l "${USER_NAME}" -d "/home/${USER_NAME}" -m \
            "$(getent passwd "${USER_UID}" | cut -d: -f1)"; \
    else \
        useradd -m -l -s /bin/bash -u "${USER_UID}" -g "${USER_GID}" "${USER_NAME}"; \
    fi && \
    echo "${USER_NAME} ALL=(ALL) NOPASSWD:ALL" >> /etc/sudoers

RUN /usr/local/libexec/base/apt-retry.sh 4 15 -- apt-get install -y --no-install-recommends \
        -o Dpkg::Options::="--force-confdef" \
        -o Dpkg::Options::="--force-confold" \
        sudo \
        ca-certificates \
        git \
        vim \
        tmux \
        terminator \
        curl \
        wget \
        && \
    apt-get clean && \
    rm -rf /var/lib/apt/lists/* && \
    dpkg-query -W > /usr/local/share/base/packages.txt

FROM devel-base AS devel

ARG USER="${USER_NAME}"
ARG GROUP="${USER_GROUP}"
ARG ENTRYPOINT_FILE="script/entrypoint.sh"
ARG CONFIG_DIR="/tmp/config"

COPY --chmod=0755 "./${ENTRYPOINT_FILE}" "/entrypoint.sh"
COPY --chmod=0755 .base/dist/script/docker/runtime/ /usr/local/lib/base/
COPY --chown="${USER}":"${GROUP}" --chmod=0755 .base/dist/config "${CONFIG_DIR}"

USER "${USER}"
ENV HOME="/home/${USER_NAME}"

RUN cat "${CONFIG_DIR}"/shell/bashrc >> "${HOME}/.bashrc" && \
    chown "${USER}":"${GROUP}" "${HOME}/.bashrc" && \
    mkdir -p "${HOME}/.bashrc.d" && \
    cp -n "${CONFIG_DIR}"/shell/bashrc.d/*.sh "${HOME}/.bashrc.d/" 2>/dev/null || true && \
    chown -R "${USER}":"${GROUP}" "${HOME}/.bashrc.d" && \
    "${CONFIG_DIR}"/shell/terminator/setup.sh && \
    "${CONFIG_DIR}"/shell/tmux/setup.sh && \
    sudo rm -rf "${CONFIG_DIR}"

WORKDIR "${HOME}/work"

EXPOSE 22

ENTRYPOINT ["/usr/local/lib/base/entrypoint.sh"]
CMD ["bash"]

# hadolint ignore=DL3006
FROM ${TEST_TOOLS_IMAGE} AS test-tools-stage

FROM devel AS devel-test

# hadolint ignore=DL3066
USER root

RUN /usr/local/libexec/base/apt-retry.sh 4 15 -- apt-get install -y --no-install-recommends \
        python3-yaml \
        && \
    apt-get clean && \
    rm -rf /var/lib/apt/lists/* && \
    dpkg-query -W > /usr/local/share/base/packages.txt

COPY --from=test-tools-stage /usr/local/bin/shellcheck /usr/local/bin/shellcheck
COPY --from=test-tools-stage /usr/local/bin/hadolint /usr/local/bin/hadolint

COPY .hadolint.yaml /lint/.hadolint.yaml
COPY Dockerfile /lint/Dockerfile
COPY script/*.sh /lint/
COPY .base/dist/script/docker/lib /lint/lib
COPY .base/dist/script/docker/wrapper /lint/wrapper
RUN shellcheck -S warning /lint/wrapper/*.sh /lint/lib/*.sh
WORKDIR /lint
RUN hadolint Dockerfile

COPY --from=test-tools-stage /opt/bats /opt/bats
COPY --from=test-tools-stage /usr/lib/bats /usr/lib/bats
RUN ln -sf /opt/bats/bin/bats /usr/local/bin/bats
ENV BATS_LIB_PATH="/usr/lib/bats"

COPY .base/dist/test/bats/smoke/shared/     /smoke_test/
COPY .base/dist/test/bats/smoke/devel-test/ /smoke_test/

ARG USER
USER "${USER}"
RUN bats /smoke_test/

FROM rust-base AS builder

SHELL ["/bin/bash", "-x", "-euo", "pipefail", "-c"]

WORKDIR /build_ws
COPY Cargo.toml Cargo.lock ./
COPY app/ app/
COPY core/ core/
COPY contract/ contract/
COPY step/ step/
COPY schema/ schema/
COPY ros/ ros/
COPY pipeline_scheduler_msgs/ pipeline_scheduler_msgs/

RUN set +u && \
    source "/opt/ros/${ROS_DISTRO}/setup.bash" && \
    colcon build --merge-install --base-paths pipeline_scheduler_msgs \
        --packages-select pipeline_scheduler_msgs --install-base /build_ws/install && \
    source /build_ws/install/setup.bash && \
    cargo build --release --locked --manifest-path ros/Cargo.toml \
        --target-dir /build_ws/target --bin pipeline_scheduler && \
    install -D -m 0755 /build_ws/target/release/pipeline_scheduler \
        /build_ws/install/lib/pipeline_scheduler/pipeline_scheduler

RUN awk '/^pub mod / {print $3}' target/release/build/ros-env-*/out/interfaces.rs | sort -u > /ros-env-packages

# hadolint ignore=DL3006
FROM ${RUNTIME_IMAGE} AS runtime

ARG DEBIAN_FRONTEND=noninteractive
ARG RUNTIME_IMAGE
ARG BASE_IMAGE_DIGEST=""

COPY --chmod=0755 .base/dist/script/docker/build/apt-retry.sh /usr/local/libexec/base/apt-retry.sh
COPY .base/dist/script/docker/build/80-base-retries /etc/apt/apt.conf.d/80-base-retries
RUN /usr/local/libexec/base/apt-retry.sh 4 15 -- apt-get install -y --no-install-recommends \
        tini \
        "ros-${ROS_DISTRO}-tf2-msgs" \
        "ros-${ROS_DISTRO}-rosbag2-interfaces" \
        && \
    apt-get clean && \
    rm -rf /var/lib/apt/lists/* && \
    mkdir -p /usr/local/share/base && \
    _ref_digest=""; \
    case "${RUNTIME_IMAGE}" in \
      *@sha256:*) _ref_digest="sha256:${RUNTIME_IMAGE##*@sha256:}" ;; \
    esac; \
    { \
      echo "base_image_ref=${RUNTIME_IMAGE}"; \
      if [ -n "${_ref_digest}" ]; then \
        echo "base_image_pin=digest"; \
      else \
        echo "base_image_pin=none"; \
      fi; \
      echo "base_image_digest=${BASE_IMAGE_DIGEST}"; \
      sed -n 's/^PRETTY_NAME=/base_os=/p' /etc/os-release; \
    } > /usr/local/share/base/base-image.env && \
    dpkg-query -W > /usr/local/share/base/packages.txt

LABEL org.opencontainers.image.base.name="${RUNTIME_IMAGE}" \
      org.opencontainers.image.base.digest="${BASE_IMAGE_DIGEST}"

ARG USER_NAME="user"
ARG USER_GROUP="user"
ARG USER_UID=1000
ARG USER_GID=1000
ARG ENTRYPOINT_FILE="script/entrypoint.sh"

RUN groupadd -g "${USER_GID}" "${USER_GROUP}" && \
    useradd -m -l -s /bin/bash -u "${USER_UID}" -g "${USER_GID}" "${USER_NAME}"

COPY --from=builder /build_ws/install /opt/pipeline_scheduler/install
RUN ln -s /opt/pipeline_scheduler/install/lib/pipeline_scheduler/pipeline_scheduler /usr/local/bin/pipeline_scheduler

COPY --chmod=0755 "./${ENTRYPOINT_FILE}" /entrypoint.sh
COPY --chmod=0755 .base/dist/script/docker/runtime/ /usr/local/lib/base/

USER "${USER_NAME}"
ENV HOME="/home/${USER_NAME}"
WORKDIR "${HOME}"

ENTRYPOINT ["/usr/local/lib/base/entrypoint.sh"]
CMD ["bash"]

FROM runtime AS runtime-test

COPY --from=test-tools-stage /opt/bats /opt/bats
COPY --from=test-tools-stage /usr/lib/bats /usr/lib/bats
ENV PATH="/opt/bats/bin:${PATH}" BATS_LIB_PATH="/usr/lib/bats"

COPY .base/dist/test/bats/smoke/shared/       /smoke_test/
COPY .base/dist/test/bats/smoke/runtime-test/ /smoke_test/
COPY test/bats/smoke/runtime-test/            /smoke_test/
COPY --from=builder /ros-env-packages         /smoke_test/

SHELL ["/bin/bash", "-eo", "pipefail", "-c"]
RUN source /entrypoint.sh && bats /smoke_test/
