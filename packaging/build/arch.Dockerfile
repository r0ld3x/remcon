# Builds the pacman package.
FROM archlinux:base-devel
RUN pacman -Syu --noconfirm --needed rust webkit2gtk-4.1 gtk3 libxkbcommon xdg-desktop-portal \
      libayatana-appindicator \
    && pacman -Scc --noconfirm
