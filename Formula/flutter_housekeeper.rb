class FlutterHousekeeper < Formula
  desc "Find and reclaim disk space Flutter projects and tooling caches leave behind"
  homepage "https://github.com/Guldem/flutter_housekeeper"
  url "https://github.com/Guldem/flutter_housekeeper/archive/refs/tags/v0.1.0.tar.gz"
  sha256 "REPLACE_WITH_SOURCE_SHA256"
  license "MIT"
  head "https://github.com/Guldem/flutter_housekeeper.git", branch: "master"

  depends_on "rust" => :build

  def install
    system "cargo", "install", *std_cargo_args
  end

  test do
    assert_match "flutter_housekeeper", shell_output("#{bin}/flutter_housekeeper --version")
  end
end
