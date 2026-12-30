{ ... }:

{
  cachix.enable = false;
  dotenv.disableHint = true;

  languages.rust = {
    enable = true;
    channel = "stable";
  };
}
