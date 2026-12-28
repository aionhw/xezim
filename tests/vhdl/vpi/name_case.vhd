-- Looked up through VPI in other cases than the declarations use.
library ieee;
use ieee.std_logic_1164.all;

entity NameCase is
  port (
    PixelClk : in std_logic;
    Data_In : in std_logic_vector(3 downto 0);
    Q_Out : out std_logic_vector(3 downto 0));
end entity;

architecture rtl of NameCase is
  signal MixedSig : std_logic_vector(3 downto 0);
begin
  MixedSig <= Data_In when PixelClk = '1' else (others => '0');
  Q_Out <= MixedSig;
end architecture;
