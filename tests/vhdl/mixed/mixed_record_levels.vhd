-- Registers of record type two instances below the entity, in two
-- chains: `long` delays `d` by four clock edges, `short` by two.
library ieee;
use ieee.std_logic_1164.all;

package level_pkg is
  type word_t is record
    a : std_ulogic_vector(3 downto 0);
    b : std_ulogic;
  end record;
  type stage_t is record
    hdr : word_t;
    count : integer range 0 to 7;
    ok : boolean;
  end record;
end package;

library ieee;
use ieee.std_logic_1164.all;
use work.level_pkg.all;

entity word_register is
  port (clk : in std_ulogic; d : in word_t; q : out word_t; odd : out boolean);
end entity;

architecture rtl of word_register is
  signal r1 : word_t := (a => "0000", b => '0');
  signal r2 : stage_t := (hdr => (a => "0000", b => '0'), count => 0, ok => false);
begin
  process (clk)
  begin
    if rising_edge(clk) then
      r1 <= d;
      r2.hdr <= r1;
      r2.count <= (r2.count + 1) mod 8;
      r2.ok <= r2.count mod 2 = 0;
    end if;
  end process;
  q <= r2.hdr;
  odd <= r2.ok;
end architecture;

library ieee;
use ieee.std_logic_1164.all;
use work.level_pkg.all;

entity word_chain is
  generic (twice : boolean);
  port (clk : in std_ulogic; d : in word_t; q : out word_t; odd : out boolean);
end entity;

architecture rtl of word_chain is
  signal m : word_t;
  signal first_odd : boolean;
begin
  first : entity work.word_register port map (clk, d, m, first_odd);
  two : if twice generate
    second : entity work.word_register port map (clk, m, q, odd);
  else generate
    q <= m;
    odd <= not first_odd;
  end generate;
end architecture;

library ieee;
use ieee.std_logic_1164.all;
use work.level_pkg.all;

entity record_levels is
  port (
    clk : in std_ulogic;
    d : in word_t;
    long, short : out word_t;
    long_odd, short_odd : out boolean);
end entity;

architecture rtl of record_levels is
begin
  l : entity work.word_chain generic map (true) port map (clk, d, long, long_odd);
  s : entity work.word_chain generic map (false) port map (clk, d, short, short_odd);
end architecture;
